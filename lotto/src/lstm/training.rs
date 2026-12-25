//! 미니배치 학습, 조기 종료, 학습률 조정과 시계열 교차검증을 수행합니다.

use std::sync::Arc;

use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;

use super::evaluation::{
    bce_and_hits, evaluate_causal_frequency_baseline, evaluate_causal_moving_avg_baseline,
};
use super::model::{ForwardCache, LottoLstmModel};
use super::model_io::ModelWeights;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn fit_model(
    model: &mut LottoLstmModel,
    dataset: &Dataset,
    epochs: usize,
    batch_size: usize,
    patience: usize,
    lr: f32,
    weight_decay: f32,
    grad_clip: f32,
    lr_patience: usize,
    verbose: bool,
    rng: &mut impl Rng,
) {
    let n_train = dataset.x_train.len();
    let has_val = !dataset.x_val.is_empty();
    let mut indices: Vec<usize> = (0..n_train).collect();

    // 검증 손실이 가장 낮은 가중치를 보관해 조기 종료 후 복원한다.
    let mut best_val_loss = f32::INFINITY;
    let mut best_epoch = 0_usize;
    let mut best_weights: Option<ModelWeights> = None;
    let mut wait = 0_usize;
    let mut lr_wait = 0_usize;
    let mut current_lr = lr;
    let mut cache = ForwardCache::with_capacity(dataset.seq_len);

    for epoch in 1..=epochs {
        indices.shuffle(rng);

        let mut train_loss_sum = 0.0_f64;
        let mut train_hits = 0_usize;

        for batch in indices.chunks(batch_size) {
            model.zero_grad();
            let batch_scale = 1.0 / (batch.len() * NUM_BALLS) as f32;

            // 배치 순서는 섞어도 각 입력 시퀀스 내부의 회차 순서는 바뀌지 않는다.
            for &idx in batch {
                let start = dataset.x_train[idx];
                let x_seq = &dataset.encoded_rows[start..start + dataset.seq_len];
                let y = &dataset.y_train[idx];
                model.forward_into(&mut cache, x_seq, Some(rng));
                let (loss, hits) = bce_and_hits(&cache.y_hat, y);
                train_loss_sum += loss;
                train_hits += hits;
                model.backward(&cache, x_seq, y, batch_scale);
            }

            if grad_clip > 0.0 {
                model.clip_gradients(grad_clip);
            }
            model.adam_step(current_lr, weight_decay);
        }

        let total_train_elems = n_train * NUM_BALLS;
        let tr_loss = (train_loss_sum / total_train_elems as f64) as f32;
        let tr_hit_rate = train_hits as f32 / (n_train * DRAW_COUNT) as f32;

        if has_val {
            let (va_loss, va_hit_rate) = model.evaluate(
                &dataset.encoded_rows,
                &dataset.x_val,
                dataset.seq_len,
                &dataset.y_val,
            );

            if verbose {
                println!(
                    "Epoch {epoch:>3}/{epochs} - loss: {tr_loss:.4} - train TOP6 적중률: {:.2}% ({:.3}개/회차) - val_loss: {va_loss:.4} - val TOP6 적중률: {:.2}% ({:.3}개/회차) - lr: {current_lr:.6}",
                    tr_hit_rate * 100.0,
                    tr_hit_rate * DRAW_COUNT as f32,
                    va_hit_rate * 100.0,
                    va_hit_rate * DRAW_COUNT as f32,
                );
            }

            if va_loss < best_val_loss {
                best_val_loss = va_loss;
                best_epoch = epoch;
                best_weights = Some(model.snapshot());
                wait = 0;
                lr_wait = 0;
            } else {
                wait += 1;
                lr_wait += 1;
                if lr_patience > 0 && lr_wait >= lr_patience && current_lr > MIN_LR {
                    let next_lr = (current_lr * 0.5).max(MIN_LR);
                    if verbose {
                        println!(
                            "Epoch {epoch}: ReduceLROnPlateau (lr: {current_lr:.6} -> {next_lr:.6})"
                        );
                    }
                    current_lr = next_lr;
                    lr_wait = 0;
                }
                if wait >= patience {
                    if verbose {
                        println!(
                            "Epoch {epoch}: early stopping (최적 val_loss: {best_val_loss:.4} at epoch {best_epoch})"
                        );
                    }
                    break;
                }
            }
        } else if verbose {
            println!(
                "Epoch {epoch:>3}/{epochs} - loss: {tr_loss:.4} - train TOP6 적중률: {:.2}% ({:.3}개/회차)",
                tr_hit_rate * 100.0,
                tr_hit_rate * DRAW_COUNT as f32,
            );
        }
    }

    if let Some(weights) = best_weights {
        if verbose {
            println!("Restoring model weights from the end of the best epoch: {best_epoch}.");
        }
        model.restore(&weights);
    }
}

fn mean_and_std(values: &[f32]) -> (f32, f32) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let n = values.len() as f32;
    let mean = values.iter().sum::<f32>() / n;
    let var = values.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / n;
    (mean, var.sqrt())
}

pub(super) fn run_walk_forward_cv(
    cfg: &LstmConfig,
    dataset: &Dataset,
    base_seed: Option<u64>,
    rng: &mut StdRng,
) {
    let total = dataset.x_train.len() + dataset.x_val.len();
    let folds = cfg.cv_folds;
    let ma_window = cfg.ma_window;
    let val_size = total / (folds + 1);
    if val_size == 0 {
        println!("[워크-포워드 CV] 건너뜀: 샘플 수({total})가 {folds}-fold 검증에 부족합니다.");
        return;
    }

    println!();
    println!(
        "[워크-포워드 CV] Expanding Window {folds}-fold 교차검증 시작 (총 {total}개 윈도우, fold 검증 크기 약 {val_size}개)"
    );

    let mut lstm_losses = Vec::with_capacity(folds);
    let mut lstm_hits = Vec::with_capacity(folds);
    let mut freq_hits = Vec::with_capacity(folds);
    let mut ma_hits = Vec::with_capacity(folds);

    // 각 fold는 과거 훈련 구간을 늘리고 바로 뒤의 시간 구간으로 평가한다.
    for fold in 0..folds {
        let train_end = val_size * (fold + 1);
        // 마지막 fold는 나머지 샘플을 모두 검증에 포함한다.
        let val_end = if fold + 1 == folds {
            total
        } else {
            train_end + val_size
        };

        let x_all = dataset.x_train.iter().chain(dataset.x_val.iter());
        let y_all = dataset.y_train.iter().chain(dataset.y_val.iter());
        let x_train = x_all.clone().take(train_end).cloned().collect();
        let y_train = y_all.clone().take(train_end).cloned().collect();
        let x_val = x_all
            .clone()
            .skip(train_end)
            .take(val_end - train_end)
            .cloned()
            .collect();
        let y_val = y_all
            .skip(train_end)
            .take(val_end - train_end)
            .cloned()
            .collect();

        let fold_ds = Dataset {
            seq_len: dataset.seq_len,
            input_size: dataset.input_size,
            x_train,
            y_train,
            x_val,
            y_val,
            rows: Vec::new(),
            encoded_rows: Arc::clone(&dataset.encoded_rows),
            skipped_non_contiguous: 0,
        };

        let mut derived_rng;
        let fold_rng: &mut StdRng = if let Some(seed) = base_seed {
            derived_rng = StdRng::seed_from_u64(seed.wrapping_add(fold as u64 + 1));
            &mut derived_rng
        } else {
            rng
        };

        let mut model = LottoLstmModel::new(dataset.input_size, cfg.dropout, fold_rng);
        fit_model(
            &mut model,
            &fold_ds,
            cfg.epochs,
            cfg.batch_size,
            cfg.patience,
            cfg.lr,
            cfg.weight_decay,
            cfg.grad_clip,
            cfg.lr_patience,
            false,
            fold_rng,
        );

        let (va_loss, va_hit_rate) = model.evaluate(
            &fold_ds.encoded_rows,
            &fold_ds.x_val,
            fold_ds.seq_len,
            &fold_ds.y_val,
        );
        let freq_hr = evaluate_causal_frequency_baseline(&fold_ds.y_train, &fold_ds.y_val)
            .map_or(0.0, |m| m.hit_rate);
        let ma_hr =
            evaluate_causal_moving_avg_baseline(&fold_ds.y_train, &fold_ds.y_val, ma_window)
                .map_or(0.0, |m| m.hit_rate);

        println!(
            "  Fold {}/{folds} (train {train_end}, val {}) - LSTM: {:.2}% (loss {va_loss:.4}) | 빈도: {:.2}% | MA({ma_window}): {:.2}%",
            fold + 1,
            val_end - train_end,
            va_hit_rate * 100.0,
            freq_hr * 100.0,
            ma_hr * 100.0,
        );

        lstm_losses.push(va_loss);
        lstm_hits.push(va_hit_rate);
        freq_hits.push(freq_hr);
        ma_hits.push(ma_hr);
    }

    let (loss_mean, loss_std) = mean_and_std(&lstm_losses);
    let (lstm_mean, lstm_std) = mean_and_std(&lstm_hits);
    let (freq_mean, freq_std) = mean_and_std(&freq_hits);
    let (ma_mean, ma_std) = mean_and_std(&ma_hits);
    println!(
        "[워크-포워드 CV 요약] LSTM TOP6: {:.2}% ± {:.2}% (평균 {:.3}개, loss {loss_mean:.4} ± {loss_std:.4})",
        lstm_mean * 100.0,
        lstm_std * 100.0,
        lstm_mean * DRAW_COUNT as f32,
    );
    println!(
        "                       빈도 기준: {:.2}% ± {:.2}% | MA({ma_window}) 기준: {:.2}% ± {:.2}% | 무작위: {:.2}%",
        freq_mean * 100.0,
        freq_std * 100.0,
        ma_mean * 100.0,
        ma_std * 100.0,
        RANDOM_TOP6_HIT_RATE * 100.0,
    );
}
