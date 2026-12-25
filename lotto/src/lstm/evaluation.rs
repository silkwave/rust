//! 번호 적중, 합계 적중, 빈도 기준선 등 모델 평가 지표를 계산합니다.

use std::collections::BTreeMap;

use super::data::LottoRow;
use super::model::LottoLstmModel;
use super::{DRAW_COUNT, NUM_BALLS};

pub(super) fn top_k_indices(y_hat: &[f32; NUM_BALLS], count: usize) -> Vec<usize> {
    let mut ranked: Vec<usize> = (0..NUM_BALLS).collect();
    ranked.sort_unstable_by(|&a, &b| y_hat[b].total_cmp(&y_hat[a]).then_with(|| a.cmp(&b)));
    ranked.truncate(count.min(NUM_BALLS));
    ranked
}

fn top6_hit_count(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> usize {
    top_k_indices(y_hat, DRAW_COUNT)
        .iter()
        .filter(|&&idx| y[idx] >= 0.5)
        .count()
}

pub(super) fn target_number_sum(y: &[f32; NUM_BALLS]) -> usize {
    y.iter()
        .enumerate()
        .filter_map(|(idx, &is_drawn)| (is_drawn >= 0.5).then_some(idx + 1))
        .sum()
}

pub(super) fn predicted_top6_sum(y_hat: &[f32; NUM_BALLS]) -> usize {
    top_k_indices(y_hat, DRAW_COUNT)
        .iter()
        .map(|&idx| idx + 1)
        .sum()
}

pub(super) fn compute_frequent_draw_sums(ys: &[[f32; NUM_BALLS]], top_n: usize) -> Vec<usize> {
    frequent_sums_by_count(ys.iter().map(target_number_sum), top_n)
}

pub(super) fn compute_frequent_draw_sums_from_rows(rows: &[LottoRow], top_n: usize) -> Vec<usize> {
    frequent_sums_by_count(
        rows.iter()
            .map(|row| row.numbers.iter().map(|&n| usize::from(n)).sum()),
        top_n,
    )
}

fn frequent_sums_by_count(sums: impl IntoIterator<Item = usize>, top_n: usize) -> Vec<usize> {
    let mut freq: BTreeMap<usize, usize> = BTreeMap::new();
    for sum in sums {
        *freq.entry(sum).or_insert(0) += 1;
    }
    let mut ranked: Vec<(usize, usize)> = freq.into_iter().collect();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut top: Vec<usize> = ranked.into_iter().take(top_n).map(|(sum, _)| sum).collect();
    top.sort_unstable();
    top
}

pub(super) fn is_frequent_draw_sum(sum: usize, frequent_sums: &[usize]) -> bool {
    frequent_sums.contains(&sum)
}

fn top6_sum_matches(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> bool {
    predicted_top6_sum(y_hat) == target_number_sum(y)
}

pub(super) fn evaluate_top6_sum_accuracy(
    model: &LottoLstmModel,
    encoded_rows: &[Vec<f32>],
    starts: &[usize],
    seq_len: usize,
    ys: &[[f32; NUM_BALLS]],
) -> Option<(usize, usize, f64)> {
    let pairs = starts.len().min(ys.len());
    if pairs == 0 {
        return None;
    }

    let mut exact_matches = 0_usize;
    for (&start, y) in starts.iter().zip(ys.iter()).take(pairs) {
        let x_seq = &encoded_rows[start..start + seq_len];
        if top6_sum_matches(&model.predict(x_seq), y) {
            exact_matches += 1;
        }
    }

    Some((exact_matches, pairs, exact_matches as f64 / pairs as f64))
}

pub(super) fn evaluate_top6_frequent_sum_rate(
    model: &LottoLstmModel,
    encoded_rows: &[Vec<f32>],
    starts: &[usize],
    seq_len: usize,
    frequent_sums: &[usize],
) -> Option<f64> {
    if starts.is_empty() || frequent_sums.is_empty() {
        return None;
    }

    let mut matches = 0_usize;
    for &start in starts {
        let x_seq = &encoded_rows[start..start + seq_len];
        if is_frequent_draw_sum(predicted_top6_sum(&model.predict(x_seq)), frequent_sums) {
            matches += 1;
        }
    }
    Some(matches as f64 / starts.len() as f64)
}

pub(super) fn six_number_combination_counts_by_sum() -> Vec<u64> {
    const MAX_SUM: usize = NUM_BALLS * DRAW_COUNT;
    let mut ways = vec![vec![0_u64; MAX_SUM + 1]; DRAW_COUNT + 1];
    ways[0][0] = 1;
    // 번호와 개수를 역순으로 순회해 각 번호를 조합에 한 번만 포함한다.
    for number in 1..=NUM_BALLS {
        for count in (1..=DRAW_COUNT).rev() {
            for sum in (number..=MAX_SUM).rev() {
                ways[count][sum] += ways[count - 1][sum - number];
            }
        }
    }
    ways.pop()
        .expect("조합 수 테이블에 6개 번호 행이 존재해야 함")
}

pub(super) fn random_sum_match_baseline(ys: &[[f32; NUM_BALLS]], counts: &[u64]) -> Option<f64> {
    if ys.is_empty() {
        return None;
    }

    let total_combinations: u64 = counts.iter().sum();
    let total_match_probability: f64 = ys
        .iter()
        .map(|target| counts[target_number_sum(target)] as f64 / total_combinations as f64)
        .sum();
    Some(total_match_probability / ys.len() as f64)
}

pub(super) fn random_frequent_sum_baseline(counts: &[u64], frequent_sums: &[usize]) -> f64 {
    let total: u64 = counts.iter().sum();
    frequent_sums.iter().map(|&sum| counts[sum]).sum::<u64>() as f64 / total as f64
}

pub(super) fn bce_and_hits(y_hat: &[f32; NUM_BALLS], y: &[f32; NUM_BALLS]) -> (f64, usize) {
    let eps = 1e-7_f64;
    let mut loss_sum = 0.0_f64;

    for (&p, &t) in y_hat.iter().zip(y.iter()) {
        let pf = (p as f64).clamp(eps, 1.0 - eps);
        let tf = t as f64;
        loss_sum -= tf * pf.ln() + (1.0 - tf) * (1.0 - pf).ln();
    }

    (loss_sum, top6_hit_count(y_hat, y))
}

pub(super) struct BaselineMetrics {
    pub(super) loss: f32,
    pub(super) hit_rate: f32,
}

fn probs_from_counts(counts: &[f64; NUM_BALLS], rounds: usize) -> [f32; NUM_BALLS] {
    let prior_total = NUM_BALLS as f64 / DRAW_COUNT as f64;
    let denom = rounds as f64 + prior_total;
    let mut probs = [0.0_f32; NUM_BALLS];
    for (p, &c) in probs.iter_mut().zip(counts.iter()) {
        *p = ((c + 1.0) / denom) as f32;
    }
    probs
}

fn score_baseline(
    y_val: &[[f32; NUM_BALLS]],
    mut predict: impl FnMut(&[f32; NUM_BALLS]) -> [f32; NUM_BALLS],
) -> BaselineMetrics {
    let mut total_loss = 0.0_f64;
    let mut total_hits = 0_usize;
    for y in y_val {
        let (loss, hits) = bce_and_hits(&predict(y), y);
        total_loss += loss;
        total_hits += hits;
    }

    BaselineMetrics {
        loss: (total_loss / (y_val.len() * NUM_BALLS) as f64) as f32,
        hit_rate: total_hits as f32 / (y_val.len() * DRAW_COUNT) as f32,
    }
}

pub(super) fn evaluate_causal_frequency_baseline(
    y_train: &[[f32; NUM_BALLS]],
    y_val: &[[f32; NUM_BALLS]],
) -> Option<BaselineMetrics> {
    if y_val.is_empty() {
        return None;
    }
    let mut counts = [0.0_f64; NUM_BALLS];
    let mut seen_rounds = 0_usize;
    for y in y_train {
        for (c, &v) in counts.iter_mut().zip(y.iter()) {
            *c += v as f64;
        }
        seen_rounds += 1;
    }

    Some(score_baseline(y_val, |y| {
        let probs = probs_from_counts(&counts, seen_rounds);
        // 현재 정답은 예측 확률을 만든 다음에만 누적해 미래 정보가 섞이지 않게 한다.
        for (c, &v) in counts.iter_mut().zip(y.iter()) {
            *c += v as f64;
        }
        seen_rounds += 1;
        probs
    }))
}

pub(super) fn evaluate_causal_moving_avg_baseline(
    y_train: &[[f32; NUM_BALLS]],
    y_val: &[[f32; NUM_BALLS]],
    window: usize,
) -> Option<BaselineMetrics> {
    if y_val.is_empty() || window == 0 {
        return None;
    }
    let mut history: Vec<[f32; NUM_BALLS]> =
        y_train.iter().rev().take(window).rev().copied().collect();
    Some(score_baseline(y_val, |y| {
        let mut counts = [0.0_f64; NUM_BALLS];
        for h in &history {
            for (c, &v) in counts.iter_mut().zip(h.iter()) {
                *c += v as f64;
            }
        }
        let probs = probs_from_counts(&counts, history.len());
        // 이동 창에도 현재 정답은 예측 뒤에 넣는다.
        history.push(*y);
        if history.len() > window {
            history.remove(0);
        }
        probs
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(indices: &[usize]) -> [f32; NUM_BALLS] {
        let mut y = [0.0_f32; NUM_BALLS];
        for &idx in indices {
            y[idx] = 1.0;
        }
        y
    }

    #[test]
    fn combination_counts_match_total_and_symmetry() {
        let counts = six_number_combination_counts_by_sum();
        assert_eq!(counts.len(), NUM_BALLS * DRAW_COUNT + 1);
        assert_eq!(counts.iter().sum::<u64>(), 8_145_060);
        let min_sum = (1..=DRAW_COUNT).sum::<usize>();
        let max_sum = (NUM_BALLS - DRAW_COUNT + 1..=NUM_BALLS).sum::<usize>();
        for offset in 0..=max_sum - min_sum {
            assert_eq!(counts[min_sum + offset], counts[max_sum - offset]);
        }
    }

    #[test]
    fn top_k_indices_breaks_ties_deterministically() {
        let mut probs = [0.0_f32; NUM_BALLS];
        assert_eq!(top_k_indices(&probs, DRAW_COUNT), vec![0, 1, 2, 3, 4, 5]);
        probs[10] = 1.0;
        assert_eq!(top_k_indices(&probs, 1), vec![10]);
    }

    #[test]
    fn bce_and_hits_reports_exact_match() {
        let y = drawn(&[0, 4, 9, 14, 29, 44]);
        let mut y_hat = [0.01_f32; NUM_BALLS];
        for &idx in &[0, 4, 9, 14, 29, 44] {
            y_hat[idx] = 0.99;
        }
        let (loss, hits) = bce_and_hits(&y_hat, &y);
        assert_eq!(hits, DRAW_COUNT);
        assert!((0.4..0.5).contains(&loss));
    }

    #[test]
    fn causal_baselines_do_not_leak_future_labels() {
        let y_train = vec![drawn(&[0, 1, 2, 3, 4, 5]); 4];
        let y_val = vec![drawn(&[0, 1, 2, 3, 4, 5])];
        let freq = evaluate_causal_frequency_baseline(&y_train, &y_val).unwrap();
        let ma = evaluate_causal_moving_avg_baseline(&y_train, &y_val, 2).unwrap();
        assert_eq!(freq.hit_rate, 1.0);
        assert_eq!(ma.hit_rate, 1.0);
        assert!(freq.loss.is_finite() && ma.loss.is_finite());
    }
}
