//! 학습, 검증, 모델 입출력, 추천 번호 옵션을 파싱합니다.

use super::config::CliConfig;
use super::parse::{
    next_option_value, parse_at_least_one, parse_checked_option, parse_option_value,
};

pub(super) fn parse_option(
    option: &str,
    args: &mut impl Iterator<Item = String>,
    cfg: &mut CliConfig,
) -> Result<bool, String> {
    match option {
        "--seq-len" => {
            cfg.lstm.seq_len = parse_checked_option(
                args,
                "--seq-len",
                "--seq-len 뒤에 정수가 필요합니다.",
                |value: &usize| *value > 0,
                "--seq-len은 1 이상이어야 합니다.",
            )?;
            Ok(true)
        }
        "--epochs" => {
            cfg.lstm.epochs =
                parse_at_least_one(args, "--epochs", "--epochs 뒤에 정수가 필요합니다.")?;
            Ok(true)
        }
        "--batch-size" => {
            cfg.lstm.batch_size =
                parse_at_least_one(args, "--batch-size", "--batch-size 뒤에 정수가 필요합니다.")?;
            Ok(true)
        }
        "--patience" => {
            cfg.lstm.patience =
                parse_at_least_one(args, "--patience", "--patience 뒤에 정수가 필요합니다.")?;
            Ok(true)
        }
        "--val-ratio" => {
            cfg.lstm.val_ratio = parse_checked_option(
                args,
                "--val-ratio",
                "--val-ratio 뒤에 실수가 필요합니다.",
                |value: &f64| (0.0..=0.5).contains(value),
                "--val-ratio는 0.0 이상 0.5 이하이어야 합니다.",
            )?;
            Ok(true)
        }
        "--lr" => {
            cfg.lstm.lr = parse_checked_option(
                args,
                "--lr",
                "--lr 뒤에 실수가 필요합니다.",
                |value: &f32| value.is_finite() && *value > 0.0,
                "--lr은 0.0보다 큰 유한한 숫자여야 합니다.",
            )?;
            Ok(true)
        }
        "--dropout" => {
            cfg.lstm.dropout = parse_checked_option(
                args,
                "--dropout",
                "--dropout 뒤에 실수가 필요합니다.",
                |value: &f32| value.is_finite() && (0.0..1.0).contains(value),
                "--dropout은 0.0 이상 1.0 미만의 유한한 숫자여야 합니다.",
            )?;
            Ok(true)
        }
        "--weight-decay" => {
            cfg.lstm.weight_decay = parse_checked_option(
                args,
                "--weight-decay",
                "--weight-decay 뒤에 실수가 필요합니다.",
                |value: &f32| value.is_finite() && (0.0..=1.0).contains(value),
                "--weight-decay는 0.0 이상 1.0 이하의 유한한 숫자여야 합니다.",
            )?;
            Ok(true)
        }
        "--grad-clip" => {
            cfg.lstm.grad_clip = parse_checked_option(
                args,
                "--grad-clip",
                "--grad-clip 뒤에 실수가 필요합니다.",
                |value: &f32| value.is_finite() && *value >= 0.0,
                "--grad-clip은 0.0 이상의 유한한 숫자여야 합니다.",
            )?;
            Ok(true)
        }
        "--lr-patience" => {
            cfg.lstm.lr_patience = parse_option_value(
                args,
                "--lr-patience",
                "--lr-patience 뒤에 정수가 필요합니다.",
            )?;
            Ok(true)
        }
        "--cv-folds" => {
            cfg.lstm.cv_folds = parse_checked_option(
                args,
                "--cv-folds",
                "--cv-folds 뒤에 정수가 필요합니다.",
                |value: &usize| *value != 1,
                "--cv-folds는 0(끔) 또는 2 이상이어야 합니다.",
            )?;
            Ok(true)
        }
        "--ma-window" => {
            cfg.lstm.ma_window = parse_checked_option(
                args,
                "--ma-window",
                "--ma-window 뒤에 정수가 필요합니다.",
                |value: &usize| *value > 0,
                "--ma-window는 1 이상이어야 합니다.",
            )?;
            Ok(true)
        }
        "--temperature" => {
            cfg.lstm.temperature = parse_checked_option(
                args,
                "--temperature",
                "--temperature 뒤에 실수가 필요합니다.",
                |value: &f64| value.is_finite() && *value > 0.0,
                "--temperature는 0.0보다 큰 유한한 숫자여야 합니다.",
            )?;
            Ok(true)
        }
        "--sets" => {
            cfg.lstm.recommend_sets = parse_checked_option(
                args,
                "--sets",
                "--sets 뒤에 정수가 필요합니다.",
                |value: &usize| *value > 0,
                "--sets는 1 이상이어야 합니다.",
            )?;
            Ok(true)
        }
        "--seed" => {
            cfg.lstm.seed = Some(parse_option_value(
                args,
                "--seed",
                "--seed 뒤에 정수가 필요합니다.",
            )?);
            Ok(true)
        }
        "--rich-features" => {
            cfg.lstm.rich_features = true;
            Ok(true)
        }
        "--save-model" => {
            cfg.lstm.save_model_path = Some(next_option_value(
                args,
                "--save-model 뒤에 파일 경로가 필요합니다.",
            )?);
            Ok(true)
        }
        "--load-model" => {
            cfg.lstm.load_model_path = Some(next_option_value(
                args,
                "--load-model 뒤에 파일 경로가 필요합니다.",
            )?);
            Ok(true)
        }
        "--predict-only" => {
            cfg.lstm.predict_only = true;
            Ok(true)
        }
        _ => Ok(false),
    }
}
