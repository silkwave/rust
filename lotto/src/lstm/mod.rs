//! CSV 데이터 준비부터 모델 학습·저장 또는 단독 추론까지 파이프라인을 조정합니다.

use std::error::Error;
use std::path::Path;

use rand::SeedableRng;
use rand::rngs::StdRng;

mod data;
mod evaluation;
mod model;
mod model_io;
mod predict;
mod training;

use data::{Dataset, LottoRow, encode_rows, prepare_dataset, read_csv_rows};
use evaluation::{
    compute_frequent_draw_sums, compute_frequent_draw_sums_from_rows,
    evaluate_causal_frequency_baseline, evaluate_causal_moving_avg_baseline,
    evaluate_top6_frequent_sum_rate, evaluate_top6_sum_accuracy, random_frequent_sum_baseline,
    random_sum_match_baseline, six_number_combination_counts_by_sum,
};
use model::LottoLstmModel;
use model_io::{ModelMetadata, load_model_file, save_model_file};
use predict::{evaluate_weighted_five_sets, print_predictions};
use training::{fit_model, run_walk_forward_cv};

pub const NUM_BALLS: usize = 45;
pub const HIDDEN_SIZE: usize = 64;
pub const DRAW_COUNT: usize = 6;
const RICH_FEATURE_SIZE: usize = NUM_BALLS * 2 + 4;
const FREQUENT_SUM_TOP_N: usize = 4;
const MODEL_MAGIC: &[u8; 14] = b"LOTTO_LSTM_V1\0";
const MODEL_FORMAT_VERSION: u32 = 1;
const MIN_LR: f32 = 1e-6;
const RANDOM_TOP6_HIT_RATE: f64 = DRAW_COUNT as f64 / NUM_BALLS as f64;
pub const DEFAULT_SEQ_LEN: usize = 1;
pub const DEFAULT_VAL_RATIO: f64 = 0.15;
pub const DROPOUT_RATE: f32 = 0.2;
pub const LEARNING_RATE: f32 = 0.001;
pub const DEFAULT_WEIGHT_DECAY: f32 = 0.0001;
pub const DEFAULT_CV_FOLDS: usize = 0;
pub const DEFAULT_EPOCHS: usize = 100;
pub const DEFAULT_BATCH_SIZE: usize = 16;
pub const DEFAULT_PATIENCE: usize = 20;
pub const DEFAULT_TEMPERATURE: f64 = 1.0;
pub const DEFAULT_RECOMMEND_SETS: usize = 5;
pub const DEFAULT_MA_WINDOW: usize = 20;
pub const DEFAULT_GRAD_CLIP: f32 = 0.0;
pub const DEFAULT_LR_PATIENCE: usize = 0;

#[derive(Debug, Clone)]
pub struct LstmConfig {
    pub csv_path: String,
    pub seq_len: usize,
    pub val_ratio: f64,
    pub epochs: usize,
    pub batch_size: usize,
    pub patience: usize,
    pub lr: f32,
    pub dropout: f32,
    pub weight_decay: f32,
    pub grad_clip: f32,
    pub lr_patience: usize,
    pub cv_folds: usize,
    pub ma_window: usize,
    pub temperature: f64,
    pub recommend_sets: usize,
    pub rich_features: bool,
    pub seed: Option<u64>,
    pub save_model_path: Option<String>,
    pub load_model_path: Option<String>,
    pub predict_only: bool,
}

impl LstmConfig {
    pub fn with_csv(csv_path: String) -> Self {
        Self {
            csv_path,
            seq_len: DEFAULT_SEQ_LEN,
            val_ratio: DEFAULT_VAL_RATIO,
            epochs: DEFAULT_EPOCHS,
            batch_size: DEFAULT_BATCH_SIZE,
            patience: DEFAULT_PATIENCE,
            lr: LEARNING_RATE,
            dropout: DROPOUT_RATE,
            weight_decay: DEFAULT_WEIGHT_DECAY,
            grad_clip: DEFAULT_GRAD_CLIP,
            lr_patience: DEFAULT_LR_PATIENCE,
            cv_folds: DEFAULT_CV_FOLDS,
            ma_window: DEFAULT_MA_WINDOW,
            temperature: DEFAULT_TEMPERATURE,
            recommend_sets: DEFAULT_RECOMMEND_SETS,
            rich_features: false,
            seed: None,
            save_model_path: None,
            load_model_path: None,
            predict_only: false,
        }
    }
}

pub(crate) use data::parse_round_and_numbers;

pub fn run_pipeline(cfg: &LstmConfig) -> Result<(), Box<dyn Error>> {
    println!();
    if !Path::new(&cfg.csv_path).exists() {
        return Err(format!("데이터 파일을 찾을 수 없습니다: '{}'", cfg.csv_path).into());
    }

    let mut rng = match cfg.seed {
        Some(seed) => {
            println!("[환경 설정] 난수 시드 고정: {seed}");
            StdRng::seed_from_u64(seed)
        }
        None => StdRng::from_entropy(),
    };

    if cfg.predict_only {
        // 단독 추론에서는 저장된 모델 메타데이터가 피처 방식과 시퀀스 길이를 정한다.
        let model_path = cfg
            .load_model_path
            .as_deref()
            .ok_or("--predict-only 사용 시 --load-model <경로>가 필요합니다.")?;
        let (meta, weights) = load_model_file(model_path)?;
        let (rows, col_count, duplicate_count) = read_csv_rows(&cfg.csv_path)?;
        println!(
            "[추론 단독 모드] 모델 로드 완료: '{model_path}' (input={}, hidden={HIDDEN_SIZE}, seq_len={}, rich_features={}, 학습 최신 회차={}회)",
            meta.input_size, meta.seq_len, meta.rich_features, meta.latest_round
        );
        println!(
            "[데이터 로드] 총 {}개 회차의 데이터가 로드되었습니다. (컬럼 수: {col_count})",
            rows.len()
        );
        if duplicate_count > 0 {
            println!("[데이터 정리] 중복 회차 {duplicate_count}건을 제거했습니다.");
        }
        if rows.len() < meta.seq_len {
            return Err(format!(
                "추론을 위해 최소 {}개 회차 데이터가 필요합니다 (현재: {}건).",
                meta.seq_len,
                rows.len()
            )
            .into());
        }

        let (_, encoded_rows) = encode_rows(&rows, meta.rich_features);
        let mut model = LottoLstmModel::new(meta.input_size, 0.0, &mut rng);
        model.restore(&weights);
        let frequent_sums = compute_frequent_draw_sums_from_rows(&rows, FREQUENT_SUM_TOP_N);
        print_predictions(
            &model,
            &rows,
            &encoded_rows,
            meta.seq_len,
            &frequent_sums,
            cfg,
            &mut rng,
        );
        return Ok(());
    }

    let feature_mode = if cfg.rich_features {
        format!("확장({RICH_FEATURE_SIZE}차원)")
    } else {
        format!("기본 멀티-핫({NUM_BALLS}차원)")
    };
    println!(
        "[환경 설정] 순수 Rust CPU 환경에서 멀티 타임스텝 LSTM(hidden={HIDDEN_SIZE}, seq_len={}, features={feature_mode}, lr={}, dropout={}, weight_decay={}, grad_clip={}, lr_patience={}) 학습을 실행합니다.",
        cfg.seq_len, cfg.lr, cfg.dropout, cfg.weight_decay, cfg.grad_clip, cfg.lr_patience
    );

    let dataset = prepare_dataset(&cfg.csv_path, cfg.seq_len, cfg.val_ratio, cfg.rich_features)?;
    let frequent_sums = compute_frequent_draw_sums(&dataset.y_train, FREQUENT_SUM_TOP_N);

    let mut model = LottoLstmModel::new(dataset.input_size, cfg.dropout, &mut rng);
    if let Some(load_path) = cfg.load_model_path.as_deref() {
        let (meta, weights) = load_model_file(load_path)?;
        if meta.input_size != dataset.input_size || meta.rich_features != cfg.rich_features {
            return Err(format!(
                "로드할 모델의 입력 피처 설정이 현재 실행과 다릅니다: 모델(input={}, rich={}) vs 현재(input={}, rich={})",
                meta.input_size, meta.rich_features, dataset.input_size, cfg.rich_features
            )
            .into());
        }
        if meta.seq_len != cfg.seq_len {
            return Err(format!(
                "로드할 모델의 시퀀스 길이가 현재 설정과 다릅니다: 모델(seq_len={}), 현재(seq_len={}). 같은 --seq-len 값으로 실행하세요.",
                meta.seq_len, cfg.seq_len
            )
            .into());
        }
        model.restore(&weights);
        println!(
            "[모델 로드] '{load_path}'에서 기존 가중치를 불러와 추가 학습합니다 (저장 당시 최신 회차: {}회).",
            meta.latest_round
        );
    }
    model.summary(dataset.seq_len);

    fit_model(
        &mut model,
        &dataset,
        cfg.epochs,
        cfg.batch_size,
        cfg.patience,
        cfg.lr,
        cfg.weight_decay,
        cfg.grad_clip,
        cfg.lr_patience,
        true,
        &mut rng,
    );

    if let Some(save_path) = cfg.save_model_path.as_deref() {
        let latest_round = dataset.rows.last().map_or(0, |r| r.round);
        let meta = ModelMetadata {
            input_size: dataset.input_size,
            hidden_size: HIDDEN_SIZE,
            output_size: NUM_BALLS,
            seq_len: dataset.seq_len,
            rich_features: cfg.rich_features,
            latest_round,
        };
        save_model_file(save_path, &meta, &model.snapshot())?;
        println!(
            "[모델 저장] 최적 가중치 및 메타데이터를 '{save_path}'에 저장했습니다 (최신 회차: {latest_round}회)."
        );
    }

    println!(
        "[비교 기준] 균등 무작위 TOP 6 기대값: {:.3}개/회차 ({:.2}%)",
        RANDOM_TOP6_HIT_RATE * DRAW_COUNT as f64,
        RANDOM_TOP6_HIT_RATE * 100.0,
    );
    if !dataset.x_val.is_empty() {
        if let Some(freq_base) =
            evaluate_causal_frequency_baseline(&dataset.y_train, &dataset.y_val)
        {
            println!(
                "[비교 기준] 전체 빈도 TOP 6: 평균 적중 {:.3}개/회차, 적중률 {:.2}% (BCE loss {:.4})",
                freq_base.hit_rate * DRAW_COUNT as f32,
                freq_base.hit_rate * 100.0,
                freq_base.loss,
            );
        }
        if let Some(ma_base) =
            evaluate_causal_moving_avg_baseline(&dataset.y_train, &dataset.y_val, cfg.ma_window)
        {
            println!(
                "[비교 기준] 최근 {}회 이동평균 TOP 6: 평균 적중 {:.3}개/회차, 적중률 {:.2}% (BCE loss {:.4})",
                cfg.ma_window,
                ma_base.hit_rate * DRAW_COUNT as f32,
                ma_base.hit_rate * 100.0,
                ma_base.loss,
            );
        }

        let sum_combination_counts = six_number_combination_counts_by_sum();
        let (val_loss, top6_hit_rate) = model.evaluate(
            &dataset.encoded_rows,
            &dataset.x_val,
            dataset.seq_len,
            &dataset.y_val,
        );
        println!(
            "[검증 TOP 6] 평균 적중 {:.3}개/회차, 적중률 {:.2}% (BCE loss {:.4})",
            top6_hit_rate * DRAW_COUNT as f32,
            top6_hit_rate * 100.0,
            val_loss,
        );
        if let Some((matches, rounds, accuracy)) = evaluate_top6_sum_accuracy(
            &model,
            &dataset.encoded_rows,
            &dataset.x_val,
            dataset.seq_len,
            &dataset.y_val,
        ) {
            let baseline =
                random_sum_match_baseline(&dataset.y_val, &sum_combination_counts).unwrap_or(0.0);
            println!(
                "[검증 1등 합계 정확도] 실제 합계와 정확히 일치: {matches}/{rounds}회 ({:.2}%), 무작위 기준 {:.4}%",
                accuracy * 100.0,
                baseline * 100.0,
            );
        }
        if let Some(frequent_sum_rate) = evaluate_top6_frequent_sum_rate(
            &model,
            &dataset.encoded_rows,
            &dataset.x_val,
            dataset.seq_len,
            &frequent_sums,
        ) {
            println!(
                "[검증 빈출 합계 부합률] TOP 6 합계가 훈련 빈출 상위 합계 {frequent_sums:?} 중 하나: {:.2}% (무작위 기준 {:.2}%)",
                frequent_sum_rate * 100.0,
                random_frequent_sum_baseline(&sum_combination_counts, &frequent_sums) * 100.0,
            );
        }
        if let Some((avg_hits, hit_rate, sum_accuracy, frequent_sum_rate)) =
            evaluate_weighted_five_sets(
                &model,
                &dataset.encoded_rows,
                &dataset.x_val,
                dataset.seq_len,
                &dataset.y_val,
                &frequent_sums,
                cfg.recommend_sets,
                cfg.temperature,
            )
        {
            println!(
                "[검증 가중치 추천 {}세트] 번호 평균 적중 {:.3}개 ({:.2}%), 실제 합계 일치율 {:.2}%, 빈출 합계 부합률 {:.2}% (무작위 빈출 합계 기준 {:.2}%)",
                cfg.recommend_sets,
                avg_hits,
                hit_rate * 100.0,
                sum_accuracy * 100.0,
                frequent_sum_rate * 100.0,
                random_frequent_sum_baseline(&sum_combination_counts, &frequent_sums) * 100.0,
            );
        }
    } else {
        println!("[검증 성능] 검증 데이터가 없어 TOP 6 및 추천 세트 성능을 계산하지 않았습니다.");
    }

    if cfg.cv_folds >= 2 {
        run_walk_forward_cv(cfg, &dataset, cfg.seed, &mut rng);
    }

    print_predictions(
        &model,
        &dataset.rows,
        &dataset.encoded_rows,
        dataset.seq_len,
        &frequent_sums,
        cfg,
        &mut rng,
    );

    Ok(())
}
