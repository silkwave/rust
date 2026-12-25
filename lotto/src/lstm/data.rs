//! 당첨 CSV를 검증하고 기본·확장 피처 및 연속 회차 학습 윈도우를 만듭니다.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Arc;

use super::*;

#[derive(Debug, Clone)]
pub(super) struct LottoRow {
    pub(super) round: u32,
    pub(super) numbers: [u8; DRAW_COUNT],
    pub(super) bonus: Option<u8>,
}

pub(crate) const MIN_CSV_COLUMNS: usize = 1 + DRAW_COUNT;

#[derive(Debug, Clone)]
pub(super) struct Dataset {
    pub(super) seq_len: usize,
    pub(super) input_size: usize,
    // 각 값은 encoded_rows에서 입력 윈도우가 시작되는 회차 인덱스다.
    pub(super) x_train: Vec<usize>,
    pub(super) y_train: Vec<[f32; NUM_BALLS]>,
    pub(super) x_val: Vec<usize>,
    pub(super) y_val: Vec<[f32; NUM_BALLS]>,
    pub(super) rows: Vec<LottoRow>,
    // 학습·검증 윈도우가 공통으로 참조해 피처 벡터 중복 저장을 피한다.
    pub(super) encoded_rows: Arc<Vec<Vec<f32>>>,
    pub(super) skipped_non_contiguous: usize,
}

pub(crate) fn parse_round_and_numbers(
    record: &csv::StringRecord,
) -> Option<(u32, [u8; DRAW_COUNT])> {
    // 회차, 번호 범위, 같은 회차 안의 중복 번호를 모두 통과한 행만 사용한다.
    if record.len() < MIN_CSV_COLUMNS {
        return None;
    }

    let round = record[0].trim().parse::<u32>().ok()?;
    let mut numbers = [0_u8; DRAW_COUNT];
    let mut seen = [false; NUM_BALLS];
    for (idx, slot) in numbers.iter_mut().enumerate() {
        let num = parse_lottery_number(&record[idx + 1])?;
        let number_idx = (num - 1) as usize;
        if seen[number_idx] {
            return None;
        }
        seen[number_idx] = true;
        *slot = num;
    }

    Some((round, numbers))
}

fn parse_bonus_number(record: &csv::StringRecord) -> Option<u8> {
    record.get(MIN_CSV_COLUMNS).and_then(parse_lottery_number)
}

fn parse_lottery_number(value: &str) -> Option<u8> {
    value
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|&number| (1..=NUM_BALLS as u8).contains(&number))
}

fn numbers_to_ohbin(numbers: &[u8]) -> [f32; NUM_BALLS] {
    let mut ohbin = [0.0_f32; NUM_BALLS];
    for &number in numbers {
        if (1..=NUM_BALLS as u8).contains(&number) {
            ohbin[(number - 1) as usize] = 1.0;
        }
    }
    ohbin
}

fn rounds_are_contiguous(previous: u32, next: u32) -> bool {
    previous.checked_add(1) == Some(next)
}

pub(super) fn rows_are_contiguous(rows: &[LottoRow]) -> bool {
    rows.windows(2)
        .all(|pair| rounds_are_contiguous(pair[0].round, pair[1].round))
}

pub(super) fn encode_rows(rows: &[LottoRow], rich_features: bool) -> (usize, Vec<Vec<f32>>) {
    if !rich_features {
        let encoded = rows
            .iter()
            .map(|r| numbers_to_ohbin(&r.numbers).to_vec())
            .collect();
        return (NUM_BALLS, encoded);
    }

    // 확장 피처의 gap은 각 번호가 마지막으로 나온 뒤 경과한 회차 수다.
    let mut gaps = [0_u32; NUM_BALLS];
    let mut encoded = Vec::with_capacity(rows.len());

    for (idx, row) in rows.iter().enumerate() {
        let is_contiguous_from_prev =
            idx > 0 && rounds_are_contiguous(rows[idx - 1].round, row.round);
        let step = if is_contiguous_from_prev {
            1
        } else if idx > 0 {
            row.round.saturating_sub(rows[idx - 1].round).max(1)
        } else {
            1
        };
        for gap in &mut gaps {
            *gap = gap.saturating_add(step);
        }

        // 확장 피처도 기본 45차원 멀티핫을 앞에 두고 통계 피처를 뒤에 붙인다.
        let mut feat = numbers_to_ohbin(&row.numbers).to_vec();
        feat.resize(RICH_FEATURE_SIZE, 0.0);
        let mut odd_count = 0_u32;
        let mut high_count = 0_u32;
        let mut sum = 0_u32;

        for &num in &row.numbers {
            let ball_idx = (num - 1) as usize;
            gaps[ball_idx] = 0;
            if num % 2 == 1 {
                odd_count += 1;
            }
            if num >= 23 {
                high_count += 1;
            }
            sum += u32::from(num);
        }

        for (i, &gap) in gaps.iter().enumerate() {
            feat[NUM_BALLS + i] = (gap as f32 / 30.0).min(1.0);
        }

        let base = NUM_BALLS * 2;
        feat[base] = odd_count as f32 / DRAW_COUNT as f32;
        feat[base + 1] = high_count as f32 / DRAW_COUNT as f32;
        feat[base + 2] = sum as f32 / 255.0;
        feat[base + 3] = row.bonus.map_or(0.0, |b| b as f32 / NUM_BALLS as f32);
        encoded.push(feat);
    }

    (RICH_FEATURE_SIZE, encoded)
}

fn build_dataset_from_rows(
    rows: Vec<LottoRow>,
    seq_len: usize,
    val_ratio: f64,
    rich_features: bool,
) -> Result<Dataset, String> {
    if seq_len == 0 {
        return Err("seq_len은 1 이상이어야 합니다.".to_string());
    }
    if rows.len() <= seq_len {
        return Err(format!(
            "seq_len={seq_len} 학습을 위해 최소 {}개 회차 이상의 데이터가 필요합니다 (로드된 회차: {}개).",
            seq_len + 1,
            rows.len()
        ));
    }

    let (input_size, encoded_rows) = encode_rows(&rows, rich_features);
    let targets: Vec<[f32; NUM_BALLS]> =
        rows.iter().map(|r| numbers_to_ohbin(&r.numbers)).collect();

    let sample_count = rows.len() - seq_len;
    let mut x_all = Vec::with_capacity(sample_count);
    let mut y_all = Vec::with_capacity(sample_count);
    let mut skipped_non_contiguous = 0_usize;

    // 누락 회차가 있는 윈도우는 제외하고, 입력 시작 인덱스와 다음 회차 타깃만 보관한다.
    for i in 0..sample_count {
        let window_rows = &rows[i..=i + seq_len];
        if !rows_are_contiguous(window_rows) {
            skipped_non_contiguous += 1;
            continue;
        }
        x_all.push(i);
        y_all.push(targets[i + seq_len]);
    }

    if x_all.is_empty() {
        return Err(format!(
            "연속된 {}개 회차 구간을 찾을 수 없습니다 (누락 회차를 먼저 수집하거나 --seq-len을 줄여주세요).",
            seq_len + 1
        ));
    }

    let split_idx = if val_ratio > 0.0 && x_all.len() > 1 {
        (((x_all.len() as f64) * (1.0 - val_ratio)) as usize).clamp(1, x_all.len() - 1)
    } else {
        x_all.len()
    };
    let x_val = x_all.split_off(split_idx);
    let x_train = x_all;
    let y_val = y_all.split_off(split_idx);
    let y_train = y_all;

    Ok(Dataset {
        seq_len,
        input_size,
        x_train,
        y_train,
        x_val,
        y_val,
        rows,
        encoded_rows: Arc::new(encoded_rows),
        skipped_non_contiguous,
    })
}

pub(super) fn read_csv_rows(
    file_path: &str,
) -> Result<(Vec<LottoRow>, usize, usize), Box<dyn Error>> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(file_path)?;

    let mut deduped: BTreeMap<u32, ([u8; DRAW_COUNT], Option<u8>)> = BTreeMap::new();
    let mut duplicate_count = 0_usize;
    let mut col_count = 0_usize;

    for result in reader.records() {
        let record = result?;
        let Some((round, numbers)) = parse_round_and_numbers(&record) else {
            continue;
        };
        let bonus = parse_bonus_number(&record);

        col_count = col_count.max(record.len());
        if deduped.insert(round, (numbers, bonus)).is_some() {
            duplicate_count += 1;
        }
    }

    let rows: Vec<LottoRow> = deduped
        .into_iter()
        .map(|(round, (numbers, bonus))| LottoRow {
            round,
            numbers,
            bonus,
        })
        .collect();

    Ok((rows, col_count, duplicate_count))
}

pub(super) fn prepare_dataset(
    file_path: &str,
    seq_len: usize,
    val_ratio: f64,
    rich_features: bool,
) -> Result<Dataset, Box<dyn Error>> {
    let (rows, col_count, duplicate_count) = read_csv_rows(file_path)?;

    println!(
        "[데이터 로드] 총 {}개 회차의 데이터가 로드되었습니다. (컬럼 수: {col_count})",
        rows.len()
    );
    if duplicate_count > 0 {
        println!("[데이터 정리] 중복 회차 {duplicate_count}건을 제거했습니다.");
    }

    let ds = build_dataset_from_rows(rows, seq_len, val_ratio, rich_features)?;
    if ds.skipped_non_contiguous > 0 {
        println!(
            "[데이터 정리] 누락 회차가 포함된 비연속 윈도우 {}건을 학습에서 제외했습니다.",
            ds.skipped_non_contiguous
        );
    }

    println!(
        "[데이터 분할] 훈련 데이터(Train): {}개 | 검증 데이터(Val): {}개",
        ds.x_train.len(),
        ds.x_val.len()
    );
    println!(
        "              입력 X 형상: ({}, {seq_len}, {}) | 출력 y 형상: ({}, {NUM_BALLS})",
        ds.x_train.len() + ds.x_val.len(),
        ds.input_size,
        ds.y_train.len() + ds.y_val.len()
    );

    Ok(ds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(round: u32) -> LottoRow {
        LottoRow {
            round,
            numbers: [1, 2, 3, 4, 5, 6],
            bonus: Some(7),
        }
    }

    #[test]
    fn parse_round_and_numbers_validates_row() {
        let valid = csv::StringRecord::from(vec!["1200", "1", "2", "3", "4", "5", "6", "7"]);
        assert_eq!(
            parse_round_and_numbers(&valid),
            Some((1200, [1, 2, 3, 4, 5, 6]))
        );
        assert_eq!(
            parse_bonus_number(&valid),
            Some(7),
        );

        let duplicate = csv::StringRecord::from(vec!["1200", "1", "1", "3", "4", "5", "6"]);
        let out_of_range = csv::StringRecord::from(vec!["1200", "0", "2", "3", "4", "5", "6"]);
        let short = csv::StringRecord::from(vec!["1200", "1", "2"]);
        assert_eq!(parse_round_and_numbers(&duplicate), None);
        assert_eq!(parse_round_and_numbers(&out_of_range), None);
        assert_eq!(parse_round_and_numbers(&short), None);
    }

    #[test]
    fn encode_rows_rich_feature_layout() {
        let rows = vec![row(1), LottoRow { numbers: [1, 2, 3, 4, 5, 7], bonus: None, ..row(2) }];
        let (size, encoded) = encode_rows(&rows, false);
        assert_eq!(size, NUM_BALLS);
        assert_eq!(encoded[0], numbers_to_ohbin(&rows[0].numbers).to_vec());

        let (rich_size, rich) = encode_rows(&rows, true);
        assert_eq!(rich_size, RICH_FEATURE_SIZE);
        let base = NUM_BALLS * 2;
        assert_eq!(rich[0][base], 0.5);
        assert_eq!(rich[0][base + 1], 0.0);
        assert_eq!(rich[0][base + 2], 21.0 / 255.0);
        assert_eq!(rich[0][base + 3], 7.0 / NUM_BALLS as f32);
        assert_eq!(rich[1][NUM_BALLS + 5], 1.0 / 30.0);
        assert_eq!(rich[1][NUM_BALLS + 6], 0.0);
    }

    #[test]
    fn build_dataset_skips_non_contiguous_windows() {
        let mut rows: Vec<LottoRow> = (1..=6).map(row).collect();
        for r in rows.iter_mut().skip(2) {
            r.round += 1;
        }
        let ds = build_dataset_from_rows(rows, 2, 0.5, false).unwrap();
        assert_eq!(ds.skipped_non_contiguous, 2);
        assert_eq!(ds.x_train.len() + ds.x_val.len(), 2);
        assert_eq!(ds.x_train.len(), 1);
        assert_eq!(ds.x_val.len(), 1);
    }
}
