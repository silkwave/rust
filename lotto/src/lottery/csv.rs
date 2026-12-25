//! CSV에서 회차를 읽고 정렬된 누적 데이터를 임시 파일을 거쳐 저장합니다.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::lstm;

use super::api::LotteryRecord;
use super::{BONUS_COLUMN, DEFAULT_PRIZE_AMOUNT, PRIZE_COUNT, PRIZE_START_COLUMN};

const CSV_HEADER: [&str; PRIZE_START_COLUMN + PRIZE_COUNT] = [
    "회차",
    "1등번호",
    "2등번호",
    "3등번호",
    "4등번호",
    "5등번호",
    "6등번호",
    "보너스",
    "1등당첨금액",
    "2등당첨금액",
    "3등당첨금액",
    "4등당첨금액",
    "5등당첨금액",
];

pub(super) fn load_existing_csv(
    file_path: &str,
) -> Result<BTreeMap<u32, LotteryRecord>, csv::Error> {
    let mut records = BTreeMap::new();
    if !Path::new(file_path).exists() {
        return Ok(records);
    }

    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(file_path)?;

    for result in reader.records() {
        let row = result?;
        let Some((round, parsed_numbers)) = lstm::parse_round_and_numbers(&row) else {
            continue;
        };

        let numbers: Vec<String> = parsed_numbers.iter().map(u8::to_string).collect();
        let bonus = row
            .get(BONUS_COLUMN)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let prizes: Vec<String> = (PRIZE_START_COLUMN..PRIZE_START_COLUMN + PRIZE_COUNT)
            .map(|i| {
                row.get(i)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| DEFAULT_PRIZE_AMOUNT.to_string())
            })
            .collect();

        // BTreeMap으로 회차를 정렬하고 중복 회차는 파일에서 나중에 나온 행으로 교체한다.
        records.insert(
            round,
            LotteryRecord {
                round,
                numbers,
                bonus,
                prizes,
            },
        );
    }

    Ok(records)
}

pub(crate) fn count_existing_rows(file_path: &str) -> Result<usize, csv::Error> {
    load_existing_csv(file_path).map(|records| records.len())
}

fn unique_tmp_path(file_path: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{file_path}.{}.{id}.tmp", std::process::id())
}

// 임시 파일을 완전히 기록하고 동기화한 뒤 교체해 중단 시 기존 CSV 손상을 줄인다.
pub(super) fn write_to_csv_atomic(
    file_path: &str,
    records: &BTreeMap<u32, LotteryRecord>,
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp_path = unique_tmp_path(file_path);
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let file = File::create(&tmp_path)?;
        let mut writer = csv::Writer::from_writer(BufWriter::new(file));
        writer.write_record(CSV_HEADER)?;

        for record in records.values() {
            let round = record.round.to_string();
            let row = std::iter::once(round.as_str())
                .chain(record.numbers.iter().map(String::as_str))
                .chain(std::iter::once(record.bonus.as_str()))
                .chain(record.prizes.iter().map(String::as_str));
            writer.write_record(row)?;
        }

        writer.flush()?;
        let file = writer
            .into_inner()
            .map_err(|e| std::io::Error::other(e.to_string()))?
            .into_inner()
            .map_err(|e| e.into_error())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, file_path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_sorts_deduplicates_and_reloads() {
        let path = std::env::temp_dir().join(format!(
            "lotto_csv_test_{}_{}.csv",
            std::process::id(),
            unique_tmp_path("x")
        ));
        let path_str = path.to_string_lossy().to_string();
        let mut records = BTreeMap::new();
        for round in [2, 1, 3] {
            records.insert(
                round,
                LotteryRecord {
                    round,
                    numbers: vec!["1", "2", "3", "4", "5", "6"]
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                    bonus: "7".to_string(),
                    prizes: vec!["0".to_string(); PRIZE_COUNT],
                },
            );
        }

        write_to_csv_atomic(&path_str, &records).unwrap();
        let loaded = load_existing_csv(&path_str).unwrap();
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded.keys().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(loaded[&3].numbers[0], "1");
        assert_eq!(loaded[&3].bonus, "7");
        assert_eq!(count_existing_rows(&path_str).unwrap(), 3);
        fs::remove_file(&path).unwrap();
    }
}
