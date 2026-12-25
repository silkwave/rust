//! 공통 인자 변환과 옵션 전체의 조합 검증을 처리합니다.

use super::config::CliConfig;
use super::fetch_options;
use super::help::print_usage;
use super::lstm_options;

use std::str::FromStr;

pub(super) fn next_option_value(
    args: &mut impl Iterator<Item = String>,
    missing_message: &str,
) -> Result<String, String> {
    args.next().ok_or_else(|| missing_message.to_string())
}

pub(super) fn parse_option_value<T: FromStr>(
    args: &mut impl Iterator<Item = String>,
    option: &str,
    missing_message: &str,
) -> Result<T, String> {
    let raw = next_option_value(args, missing_message)?;
    raw.parse()
        .map_err(|_| format!("잘못된 {option} 값: {raw}"))
}

pub(super) fn parse_checked_option<T: FromStr>(
    args: &mut impl Iterator<Item = String>,
    option: &str,
    missing_message: &str,
    is_valid: impl FnOnce(&T) -> bool,
    invalid_message: &str,
) -> Result<T, String> {
    let value = parse_option_value(args, option, missing_message)?;
    if is_valid(&value) {
        Ok(value)
    } else {
        Err(invalid_message.to_string())
    }
}

pub(super) fn parse_at_least_one<T: FromStr + From<u8> + Ord>(
    args: &mut impl Iterator<Item = String>,
    option: &str,
    missing_message: &str,
) -> Result<T, String> {
    // 0은 사용자가 입력해도 기존 CLI 동작처럼 1로 보정한다.
    Ok(parse_option_value::<T>(args, option, missing_message)?.max(T::from(1)))
}

pub(crate) fn parse_args(
    args: impl IntoIterator<Item = String>,
) -> Result<Option<CliConfig>, String> {
    let mut cfg = CliConfig::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Ok(None);
            }
            _ => {
                // 옵션 파서는 모르는 옵션에 대해 false를 돌려주므로 다음 파서가 시도된다.
                let handled = fetch_options::parse_option(arg.as_str(), &mut iter, &mut cfg)?
                    || lstm_options::parse_option(arg.as_str(), &mut iter, &mut cfg)?;
                if !handled {
                    return Err(format!("알 수 없는 옵션: {arg} (--help 참고)"));
                }
            }
        }
    }

    if !cfg.delay_min.is_finite()
        || !cfg.delay_max.is_finite()
        || cfg.delay_min < 0.0
        || cfg.delay_max < cfg.delay_min
    {
        return Err(
            "대기 시간은 유한한 숫자이며 0 <= delay_min <= delay_max 이어야 합니다.".to_string(),
        );
    }
    if cfg.lstm.predict_only && cfg.lstm.load_model_path.is_none() {
        return Err("--predict-only 옵션에는 --load-model <경로>가 필요합니다.".to_string());
    }
    if cfg.lstm.predict_only && cfg.skip_train {
        return Err("--predict-only와 --skip-train은 함께 사용할 수 없습니다.".to_string());
    }

    Ok(Some(cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> impl Iterator<Item = String> {
        items.iter().map(|s| s.to_string())
    }

    #[test]
    fn rejects_invalid_combinations() {
        assert!(parse_args(args(&["--predict-only"])).is_err());
        assert!(parse_args(args(&[
            "--predict-only",
            "--skip-train",
            "--load-model",
            "m.bin",
        ]))
        .is_err());
        assert!(parse_args(args(&["--delay-min", "2", "--delay-max", "1"])).is_err());
        assert!(parse_args(args(&["--seq-len", "0"])).is_err());
        assert!(parse_args(args(&["--lr", "nan"])).is_err());
        assert!(parse_args(args(&["--unknown-option"])).is_err());
    }

    #[test]
    fn parses_values_and_syncs_csv_path() {
        let cfg = parse_args(args(&[
            "--out", "sample.csv",
            "--seq-len", "5",
            "--start", "0",
            "--rich-features",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(cfg.out_path, "sample.csv");
        assert_eq!(cfg.lstm.csv_path, "sample.csv");
        assert_eq!(cfg.lstm.seq_len, 5);
        assert_eq!(cfg.start_round, Some(1));
        assert!(cfg.lstm.rich_features);
    }
}
