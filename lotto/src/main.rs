//! CLI 설정을 바탕으로 데이터 수집, 학습, 추론 단계를 순서대로 실행합니다.

mod cli;
mod lottery;
mod lstm;

use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cfg = match cli::parse_args(env::args().skip(1)) {
        Ok(Some(c)) => c,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("인자 오류: {e}");
            return ExitCode::FAILURE;
        }
    };

    // 수집 단계와 학습·추론 단계는 각각 옵션으로 생략할 수 있다.
    let total_rows = if cfg.skip_fetch {
        if !Path::new(&cfg.out_path).exists() {
            eprintln!("데이터 파일을 찾을 수 없습니다: '{}'", cfg.out_path);
            return ExitCode::FAILURE;
        }
        println!(
            "[수집 건너뜀] 기존 CSV('{}')로 바로 학습·예측을 진행합니다.",
            cfg.out_path
        );
        match lottery::count_existing_rows(&cfg.out_path) {
            Ok(count) => count,
            Err(e) => {
                eprintln!("CSV 파일 로드 중 오류 발생('{}'): {e}", cfg.out_path);
                return ExitCode::FAILURE;
            }
        }
    } else {
        match lottery::collect_lottery_data(&cfg) {
            Ok(count) => count,
            Err(e) => {
                eprintln!("데이터 수집 중 오류 발생: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    if cfg.skip_train {
        println!("[학습 건너뜀] --skip-train 옵션으로 LSTM 학습·예측을 생략합니다.");
        return ExitCode::SUCCESS;
    }

    if !cfg.lstm.predict_only {
        let min_required = cfg.lstm.seq_len + 1;
        if total_rows < min_required {
            eprintln!(
                "LSTM 학습을 건너뜁니다: seq_len={} 학습에는 최소 {min_required}개 회차가 필요합니다 (현재: {total_rows}건, 파일: '{}').",
                cfg.lstm.seq_len, cfg.out_path
            );
            return ExitCode::FAILURE;
        }
    }

    if let Err(e) = lstm::run_pipeline(&cfg.lstm) {
        eprintln!("LSTM 학습·예측 중 오류 발생: {e}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
