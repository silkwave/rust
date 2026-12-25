//! 모델 확률로 번호를 비복원 추첨하고 검증·예측 결과를 출력합니다.

use super::data::rows_are_contiguous;
use rand::Rng;
use rand::rngs::StdRng;

use super::evaluation::{is_frequent_draw_sum, target_number_sum, top_k_indices};
use super::*;

#[derive(Copy, Clone)]
enum SamplingMethod {
    Weighted,
    TopK,
}

fn frequent_sum_suffix(sum: usize, frequent_sums: &[usize]) -> &'static str {
    if is_frequent_draw_sum(sum, frequent_sums) {
        ", 빈출 합계"
    } else {
        ""
    }
}

fn sample_numbers_from_probability(
    nums_prob: &[f32; NUM_BALLS],
    count: usize,
    method: SamplingMethod,
    temperature: f64,
    rng: &mut impl Rng,
) -> Vec<usize> {
    let count = count.min(NUM_BALLS);

    if matches!(method, SamplingMethod::TopK) {
        let mut selected: Vec<usize> = top_k_indices(nums_prob, count)
            .into_iter()
            .map(|idx| idx + 1)
            .collect();
        selected.sort_unstable();
        return selected;
    }

    let temp = if temperature.is_finite() {
        temperature.max(1e-5)
    } else {
        1.0
    };
    let log_probs: Vec<f64> = nums_prob
        .iter()
        .map(|&p| {
            let safe_p = if p.is_finite() {
                (p as f64).clamp(1e-7, 1.0)
            } else {
                1e-7
            };
            safe_p.ln() / temp
        })
        .collect();
    let max_log = log_probs
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f64::NEG_INFINITY, f64::max);

    let mut weights: Vec<(usize, f64)> = log_probs
        .into_iter()
        .enumerate()
        .map(|(i, lp)| {
            let w = (lp - max_log).exp();
            (i + 1, if w.is_finite() { w } else { 0.0 })
        })
        .collect();

    let mut selected = Vec::with_capacity(count);
    // 선택한 항목은 후보 목록에서 제거해 한 세트 안에 같은 번호가 다시 나오지 않게 한다.
    for _ in 0..count {
        let total: f64 = weights.iter().map(|(_, w)| *w).sum();
        let pick_idx = if !total.is_finite() || total <= 0.0 {
            rng.gen_range(0..weights.len())
        } else {
            let mut threshold = rng.gen_range(0.0..total);
            let mut chosen = weights.len() - 1;

            for (idx, (_, w)) in weights.iter().enumerate() {
                if threshold < *w {
                    chosen = idx;
                    break;
                }
                threshold -= *w;
            }
            chosen
        };

        let (num, _) = weights.swap_remove(pick_idx);
        selected.push(num);
    }

    selected.sort_unstable();
    selected
}

#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate_weighted_five_sets(
    model: &LottoLstmModel,
    encoded_rows: &[Vec<f32>],
    starts: &[usize],
    seq_len: usize,
    ys: &[[f32; NUM_BALLS]],
    frequent_sums: &[usize],
    recommend_sets: usize,
    temperature: f64,
) -> Option<(f32, f32, f32, f32)> {
    if starts.is_empty() || ys.is_empty() || recommend_sets == 0 {
        return None;
    }

    let mut rng = StdRng::seed_from_u64(42);
    let mut total_hits = 0_usize;
    let mut total_sets = 0_usize;
    let mut total_sum_matches = 0_usize;
    let mut total_frequent_sum_matches = 0_usize;

    for (&start, y) in starts.iter().zip(ys.iter()) {
        let x_seq = &encoded_rows[start..start + seq_len];
        let probs = model.predict(x_seq);
        for _ in 0..recommend_sets {
            let nums = sample_numbers_from_probability(
                &probs,
                DRAW_COUNT,
                SamplingMethod::Weighted,
                temperature,
                &mut rng,
            );
            total_hits += nums.iter().filter(|&&n| y[n - 1] >= 0.5).count();
            let predicted_sum: usize = nums.iter().sum();
            if predicted_sum == target_number_sum(y) {
                total_sum_matches += 1;
            }
            if is_frequent_draw_sum(predicted_sum, frequent_sums) {
                total_frequent_sum_matches += 1;
            }
            total_sets += 1;
        }
    }

    let avg_hits = total_hits as f32 / total_sets as f32;
    Some((
        avg_hits,
        avg_hits / DRAW_COUNT as f32,
        total_sum_matches as f32 / total_sets as f32,
        total_frequent_sum_matches as f32 / total_sets as f32,
    ))
}

pub(super) fn print_predictions(
    model: &LottoLstmModel,
    rows: &[LottoRow],
    encoded_rows: &[Vec<f32>],
    seq_len: usize,
    frequent_sums: &[usize],
    cfg: &LstmConfig,
    rng: &mut impl Rng,
) {
    let recommend_sets = cfg.recommend_sets;
    let temperature = cfg.temperature;
    let input_rows = &rows[rows.len() - seq_len..];
    if !rows_are_contiguous(input_rows) {
        eprintln!(
            "경고: 예측 입력으로 쓰인 최근 {seq_len}개 회차에 누락 구간이 포함되어 있습니다. 누락 회차를 보충하려면 --fill-gaps 옵션을 사용하세요."
        );
    }
    let first_input_round = input_rows[0].round;
    let latest = input_rows
        .last()
        .expect("데이터셋에 최소 1개 행이 존재해야 함");
    let latest_round = latest.round;
    let latest_numbers = latest.numbers;
    let latest_sum: u32 = latest_numbers.iter().map(|&n| u32::from(n)).sum();
    let next_round = latest_round + 1;

    println!("{}", "=".repeat(60));
    if seq_len > 1 {
        println!(
            "● 입력으로 사용된 최근 회차: {first_input_round}회 ~ {latest_round}회 (총 {seq_len}회차)"
        );
    }
    println!("● 현재 데이터상 최신 회차 : {latest_round}회");
    println!("● 최신 회차 실제 당첨번호 : {latest_numbers:?} (합계: {latest_sum})");
    println!("● 모델이 예측할 목표 회차 : {next_round}회");
    println!("● 참고 빈출 합계(상위 {FREQUENT_SUM_TOP_N}): {frequent_sums:?}");
    println!("{}", "=".repeat(60));

    let latest_seq = &encoded_rows[encoded_rows.len() - seq_len..];
    let next_pred_probs = model.predict(latest_seq);

    println!(
        "\n[ {next_round}회차 추천 번호 (가중치 확률 기반 비복원 추첨 {recommend_sets}세트, temp={temperature}) ]"
    );
    for set_idx in 1..=recommend_sets {
        let nums = sample_numbers_from_probability(
            &next_pred_probs,
            DRAW_COUNT,
            SamplingMethod::Weighted,
            temperature,
            rng,
        );
        let sum: usize = nums.iter().sum();
        println!(
            "  세트 {set_idx}: {nums:?} (합계: {sum}{})",
            frequent_sum_suffix(sum, frequent_sums)
        );
    }

    let top6 = sample_numbers_from_probability(
        &next_pred_probs,
        DRAW_COUNT,
        SamplingMethod::TopK,
        temperature,
        rng,
    );
    println!("\n[ {next_round}회차 모델 예측 확률 상위 TOP 6 번호 ]");
    let top6_sum: usize = top6.iter().sum();
    println!(
        "  TOP 6 : {top6:?} (합계: {top6_sum}{})",
        frequent_sum_suffix(top6_sum, frequent_sums)
    );
    println!("{}", "=".repeat(60));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weighted_sampling_draws_unique_numbers() {
        let mut rng = StdRng::seed_from_u64(1);
        let probs = [0.1_f32; NUM_BALLS];
        let nums = sample_numbers_from_probability(
            &probs,
            DRAW_COUNT,
            SamplingMethod::Weighted,
            1.0,
            &mut rng,
        );
        assert_eq!(nums.len(), DRAW_COUNT);
        assert!(nums.windows(2).all(|w| w[0] < w[1]));
        assert!(nums.iter().all(|&n| (1..=NUM_BALLS).contains(&n)));
    }
}
