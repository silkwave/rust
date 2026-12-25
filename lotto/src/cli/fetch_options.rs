//! CSV 경로, 회차 범위, 요청 간격 등 데이터 수집 옵션을 파싱합니다.

use super::config::CliConfig;
use super::parse::{next_option_value, parse_at_least_one, parse_option_value};

pub(super) fn parse_option(
    option: &str,
    args: &mut impl Iterator<Item = String>,
    cfg: &mut CliConfig,
) -> Result<bool, String> {
    match option {
        "--out" => {
            let path = next_option_value(args, "--out 뒤에 파일 경로가 필요합니다.")?;
            cfg.lstm.csv_path = path.clone();
            cfg.out_path = path;
            Ok(true)
        }
        "--start" => {
            cfg.start_round = Some(parse_at_least_one::<u32>(
                args,
                "--start",
                "--start 뒤에 회차 번호가 필요합니다.",
            )?);
            Ok(true)
        }
        "--end" => {
            cfg.end_round = Some(parse_at_least_one::<u32>(
                args,
                "--end",
                "--end 뒤에 회차 번호가 필요합니다.",
            )?);
            Ok(true)
        }
        "--delay-min" => {
            cfg.delay_min = parse_option_value::<f64>(
                args,
                "--delay-min",
                "--delay-min 뒤에 초 단위 숫자가 필요합니다.",
            )?;
            Ok(true)
        }
        "--delay-max" => {
            cfg.delay_max = parse_option_value::<f64>(
                args,
                "--delay-max",
                "--delay-max 뒤에 초 단위 숫자가 필요합니다.",
            )?;
            Ok(true)
        }
        "--overwrite" => Ok({
            cfg.overwrite = true;
            true
        }),
        "--fill-gaps" => Ok({
            cfg.fill_gaps = true;
            true
        }),
        "--max-failures" => {
            cfg.max_consecutive_failures = parse_at_least_one::<usize>(
                args,
                "--max-failures",
                "--max-failures 뒤에 정수가 필요합니다.",
            )?;
            Ok(true)
        }
        "--skip-fetch" => Ok({
            cfg.skip_fetch = true;
            true
        }),
        "--skip-train" => Ok({
            cfg.skip_train = true;
            true
        }),
        _ => Ok(false),
    }
}
