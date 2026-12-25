mod lstm;

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use chrono::{FixedOffset, NaiveDate, Utc};
use rand::Rng;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{
    ACCEPT, ACCEPT_LANGUAGE, CONNECTION, CONTENT_TYPE, HeaderMap, HeaderValue, REFERER, USER_AGENT,
};
use reqwest::redirect::Policy;
use serde_json::Value;
use thiserror::Error;

use lstm::LstmConfig;

const RESULT_PAGE: &str = "https://www.dhlottery.co.kr/lt645/result";
const BASE_URL: &str = "https://www.dhlottery.co.kr/lt645/selectPstLt645Info.do";
const DEFAULT_CSV_PATH: &str = "lotto.csv";
const MAX_RETRIES: u32 = 4;
const SAVE_EVERY: usize = 10;
const DEFAULT_MAX_CONSECUTIVE_FAILURES: usize = 5;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

const CSV_HEADER: [&str; 13] = [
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

/// 동행복권에 의해 차단(errorPage)되었거나 정상 응답이 아닌 경우의 오류
#[derive(Debug, Error)]
enum FetchError {
    #[error("{0}")]
    Blocked(String),
    #[error("HTTP 요청 오류: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON 파싱 오류: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LotteryRecord {
    round: u32,
    numbers: Vec<String>,
    bonus: String,
    prizes: Vec<String>,
}

struct CliConfig {
    out_path: String,
    start_round: Option<u32>,
    end_round: Option<u32>,
    delay_min: f64,
    delay_max: f64,
    overwrite: bool,
    fill_gaps: bool,
    max_consecutive_failures: usize,
    skip_fetch: bool,
    skip_train: bool,
    lstm: LstmConfig,
}

impl Default for CliConfig {
    fn default() -> Self {
        Self {
            out_path: DEFAULT_CSV_PATH.to_string(),
            start_round: None,
            end_round: None,
            delay_min: 0.5,
            delay_max: 1.2,
            overwrite: false,
            fill_gaps: false,
            max_consecutive_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            skip_fetch: false,
            skip_train: false,
            lstm: LstmConfig::with_csv(DEFAULT_CSV_PATH.to_string()),
        }
    }
}

fn print_usage() {
    println!(
        "사용법: cargo run --release -- [옵션]\n\
         \n\
         [수집 옵션]\n\
           --out <경로>           저장/학습할 CSV 파일 경로 (기본값: {DEFAULT_CSV_PATH})\n\
           --start <회차>         수집 시작 회차 (기본값: 기존 CSV 최신 회차 + 1, 없으면 1)\n\
           --end <회차>           수집 종료 회차 (기본값: API 최신 회차)\n\
           --delay-min <초>       요청 간 최소 대기 시간 (기본값: 0.5)\n\
           --delay-max <초>       요청 간 최대 대기 시간 (기본값: 1.2)\n\
           --overwrite            이미 CSV에 있는 회차도 다시 조회해 덮어쓰기\n\
           --fill-gaps            1회차부터 종료 회차까지 중간 누락 회차도 모두 채우기\n\
           --max-failures <횟수>  연속 실패 시 안전 중단할 횟수 (기본값: {DEFAULT_MAX_CONSECUTIVE_FAILURES})\n\
           --skip-fetch           수집을 건너뛰고 기존 CSV로 바로 학습·예측 실행\n\
         \n\
         [LSTM 학습·예측 옵션]\n\
           --seq-len <N>          입력으로 사용할 연속 회차 수 (기본값: {})\n\
           --epochs <N>           최대 학습 에포크 수 (기본값: {})\n\
           --batch-size <N>       미니배치 크기 (기본값: {})\n\
           --patience <N>         EarlyStopping 대기 에포크 수 (기본값: {})\n\
           --val-ratio <F>        검증 데이터 비율 (0.0~0.5, 기본값: {})\n\
           --lr <F>               초기 학습률 (> 0.0, 기본값: {})\n\
           --dropout <F>          드롭아웃 비율 (0.0 이상 1.0 미만, 기본값: {})\n\
           --weight-decay <F>     AdamW 가중치 감쇠 (0.0~1.0, 기본값: {})\n\
           --grad-clip <F>        기울기 L2 norm 클리핑 한도 (0=끔, 기본값: {})\n\
           --lr-patience <N>      ReduceLROnPlateau 대기 에포크 수 (0=끔, 기본값: {})\n\
           --cv-folds <N>         워크-포워드 교차검증 fold 수 (0=끔, 2 이상 권장, 기본값: {})\n\
           --ma-window <N>        이동평균 베이스라인 창 크기 (기본값: {})\n\
           --temperature <F>      가중치 샘플링 온도 (> 0.0, 기본값: {})\n\
           --sets <N>             가중치 추천 세트 수 (기본값: {})\n\
           --seed <N>             재현 가능한 학습/추론 난수 시드\n\
           --rich-features        확장 통계 피처(94차원: gap/홀짝/고저/합계/보너스) 사용\n\
           --save-model <경로>    학습 완료된 최적 가중치 및 메타데이터 저장\n\
           --load-model <경로>    저장된 모델 가중치 불러오기 (추가 학습 또는 추론)\n\
           --predict-only         학습 없이 --load-model 가중치로 다음 회차만 추론\n\
           --svg <경로>           학습 곡선 SVG 저장 경로 (기본값: {})\n\
           --skip-train           수집만 하고 LSTM 학습·예측은 건너뛰기\n\
           -h, --help             도움말 출력",
        lstm::DEFAULT_SEQ_LEN,
        lstm::DEFAULT_EPOCHS,
        lstm::DEFAULT_BATCH_SIZE,
        lstm::DEFAULT_PATIENCE,
        lstm::DEFAULT_VAL_RATIO,
        lstm::LEARNING_RATE,
        lstm::DROPOUT_RATE,
        lstm::DEFAULT_WEIGHT_DECAY,
        lstm::DEFAULT_GRAD_CLIP,
        lstm::DEFAULT_LR_PATIENCE,
        lstm::DEFAULT_CV_FOLDS,
        lstm::DEFAULT_MA_WINDOW,
        lstm::DEFAULT_TEMPERATURE,
        lstm::DEFAULT_RECOMMEND_SETS,
        lstm::DEFAULT_SVG_PATH,
    );
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<CliConfig>, String> {
    let mut cfg = CliConfig::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Ok(None);
            }
            "--out" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--out 뒤에 파일 경로가 필요합니다.".to_string())?;
                cfg.lstm.csv_path = path.clone();
                cfg.out_path = path;
            }
            "--start" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--start 뒤에 회차 번호가 필요합니다.".to_string())?;
                let v: u32 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --start 값: {raw}"))?;
                cfg.start_round = Some(v.max(1));
            }
            "--end" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--end 뒤에 회차 번호가 필요합니다.".to_string())?;
                let v: u32 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --end 값: {raw}"))?;
                cfg.end_round = Some(v.max(1));
            }
            "--delay-min" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--delay-min 뒤에 초 단위 숫자가 필요합니다.".to_string())?;
                cfg.delay_min = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --delay-min 값: {raw}"))?;
            }
            "--delay-max" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--delay-max 뒤에 초 단위 숫자가 필요합니다.".to_string())?;
                cfg.delay_max = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --delay-max 값: {raw}"))?;
            }
            "--overwrite" => cfg.overwrite = true,
            "--fill-gaps" => cfg.fill_gaps = true,
            "--max-failures" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--max-failures 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --max-failures 값: {raw}"))?;
                cfg.max_consecutive_failures = v.max(1);
            }
            "--skip-fetch" => cfg.skip_fetch = true,
            "--skip-train" => cfg.skip_train = true,
            "--seq-len" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--seq-len 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --seq-len 값: {raw}"))?;
                if v == 0 {
                    return Err("--seq-len은 1 이상이어야 합니다.".to_string());
                }
                cfg.lstm.seq_len = v;
            }
            "--epochs" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--epochs 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --epochs 값: {raw}"))?;
                cfg.lstm.epochs = v.max(1);
            }
            "--batch-size" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--batch-size 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --batch-size 값: {raw}"))?;
                cfg.lstm.batch_size = v.max(1);
            }
            "--patience" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--patience 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --patience 값: {raw}"))?;
                cfg.lstm.patience = v.max(1);
            }
            "--val-ratio" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--val-ratio 뒤에 실수가 필요합니다.".to_string())?;
                let v: f64 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --val-ratio 값: {raw}"))?;
                if !(0.0..=0.5).contains(&v) {
                    return Err("--val-ratio는 0.0 이상 0.5 이하이어야 합니다.".to_string());
                }
                cfg.lstm.val_ratio = v;
            }
            "--lr" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--lr 뒤에 실수가 필요합니다.".to_string())?;
                let v: f32 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --lr 값: {raw}"))?;
                if !v.is_finite() || v <= 0.0 {
                    return Err("--lr은 0.0보다 큰 유한한 숫자여야 합니다.".to_string());
                }
                cfg.lstm.lr = v;
            }
            "--dropout" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--dropout 뒤에 실수가 필요합니다.".to_string())?;
                let v: f32 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --dropout 값: {raw}"))?;
                if !v.is_finite() || !(0.0..1.0).contains(&v) {
                    return Err("--dropout은 0.0 이상 1.0 미만의 유한한 숫자여야 합니다.".to_string());
                }
                cfg.lstm.dropout = v;
            }
            "--weight-decay" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--weight-decay 뒤에 실수가 필요합니다.".to_string())?;
                let v: f32 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --weight-decay 값: {raw}"))?;
                if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                    return Err("--weight-decay는 0.0 이상 1.0 이하의 유한한 숫자여야 합니다.".to_string());
                }
                cfg.lstm.weight_decay = v;
            }
            "--grad-clip" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--grad-clip 뒤에 실수가 필요합니다.".to_string())?;
                let v: f32 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --grad-clip 값: {raw}"))?;
                if !v.is_finite() || v < 0.0 {
                    return Err("--grad-clip은 0.0 이상의 유한한 숫자여야 합니다.".to_string());
                }
                cfg.lstm.grad_clip = v;
            }
            "--lr-patience" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--lr-patience 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --lr-patience 값: {raw}"))?;
                cfg.lstm.lr_patience = v;
            }
            "--cv-folds" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--cv-folds 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --cv-folds 값: {raw}"))?;
                if v == 1 {
                    return Err("--cv-folds는 0(끔) 또는 2 이상이어야 합니다.".to_string());
                }
                cfg.lstm.cv_folds = v;
            }
            "--ma-window" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--ma-window 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --ma-window 값: {raw}"))?;
                if v == 0 {
                    return Err("--ma-window는 1 이상이어야 합니다.".to_string());
                }
                cfg.lstm.ma_window = v;
            }
            "--temperature" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--temperature 뒤에 실수가 필요합니다.".to_string())?;
                let v: f64 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --temperature 값: {raw}"))?;
                if !v.is_finite() || v <= 0.0 {
                    return Err("--temperature는 0.0보다 큰 유한한 숫자여야 합니다.".to_string());
                }
                cfg.lstm.temperature = v;
            }
            "--sets" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--sets 뒤에 정수가 필요합니다.".to_string())?;
                let v: usize = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --sets 값: {raw}"))?;
                if v == 0 {
                    return Err("--sets는 1 이상이어야 합니다.".to_string());
                }
                cfg.lstm.recommend_sets = v;
            }
            "--seed" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--seed 뒤에 정수가 필요합니다.".to_string())?;
                let v: u64 = raw
                    .parse()
                    .map_err(|_| format!("잘못된 --seed 값: {raw}"))?;
                cfg.lstm.seed = Some(v);
            }
            "--rich-features" => cfg.lstm.rich_features = true,
            "--save-model" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--save-model 뒤에 파일 경로가 필요합니다.".to_string())?;
                cfg.lstm.save_model_path = Some(path);
            }
            "--load-model" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--load-model 뒤에 파일 경로가 필요합니다.".to_string())?;
                cfg.lstm.load_model_path = Some(path);
            }
            "--predict-only" => cfg.lstm.predict_only = true,
            "--svg" => {
                cfg.lstm.svg_path = iter
                    .next()
                    .ok_or_else(|| "--svg 뒤에 파일 경로가 필요합니다.".to_string())?;
            }
            other => {
                return Err(format!("알 수 없는 옵션: {other} (--help 참고)"));
            }
        }
    }

    if !cfg.delay_min.is_finite()
        || !cfg.delay_max.is_finite()
        || cfg.delay_min < 0.0
        || cfg.delay_max < cfg.delay_min
    {
        return Err("대기 시간은 유한한 숫자이며 0 <= delay_min <= delay_max 이어야 합니다.".to_string());
    }
    if cfg.lstm.predict_only && cfg.lstm.load_model_path.is_none() {
        return Err("--predict-only 옵션에는 --load-model <경로>가 필요합니다.".to_string());
    }
    if cfg.lstm.predict_only && cfg.skip_train {
        return Err("--predict-only와 --skip-train은 함께 사용할 수 없습니다.".to_string());
    }

    Ok(Some(cfg))
}

fn build_client() -> Result<Client, reqwest::Error> {
    let mut headers = HeaderMap::new();
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        ),
    );
    headers.insert(REFERER, HeaderValue::from_static(RESULT_PAGE));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json, text/javascript, */*; q=0.01"),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("ko-KR,ko;q=0.9,en-US;q=0.8"),
    );
    headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));

    Client::builder()
        .default_headers(headers)
        .cookie_store(true)
        .redirect(Policy::default())
        .timeout(REQUEST_TIMEOUT)
        .build()
}

fn warm_up(client: &Client) {
    match client.get(RESULT_PAGE).send() {
        Ok(resp) => {
            if resp.url().as_str().contains("errorPage") {
                println!(
                    "경고: 동행복권이 세션 초기화 요청을 차단했습니다. 잠시 후 재시도하세요."
                );
            }
        }
        Err(e) => {
            println!("세션 초기화 실패(무시하고 진행합니다): {e}");
        }
    }
}

fn get_estimated_round() -> u32 {
    let first_draw = NaiveDate::from_ymd_opt(2002, 12, 7)
        .and_then(|d| d.and_hms_opt(20, 45, 0))
        .expect("유효한 1회차 추첨 일시");
    let kst = FixedOffset::east_opt(9 * 3600).expect("유효한 KST 오프셋");
    let now = Utc::now().with_timezone(&kst).naive_local();
    if now < first_draw {
        return 1;
    }
    let weeks = (now - first_draw).num_seconds() / (7 * 24 * 3600);
    (1 + weeks) as u32
}

fn fetch_json_once(client: &Client, url: &str) -> Result<Value, FetchError> {
    let resp = client
        .get(url)
        .header("X-Requested-With", "XMLHttpRequest")
        .send()?;

    if resp.url().as_str().contains("errorPage") {
        return Err(FetchError::Blocked(format!(
            "접속 차단으로 errorPage로 리다이렉트됨 (응답 코드 {})",
            resp.status().as_u16()
        )));
    }
    if resp.status() != StatusCode::OK {
        return Err(FetchError::Blocked(format!(
            "HTTP {}",
            resp.status().as_u16()
        )));
    }

    let is_json = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("json"));

    let body = resp.text()?;
    if !is_json {
        return Err(FetchError::Blocked(format!(
            "차단 안내 HTML 페이지가 응답됨 ({} bytes)",
            body.len()
        )));
    }

    Ok(serde_json::from_str(&body)?)
}

fn request_with_retry(client: &Client, url: &str, max_retries: u32) -> Option<Value> {
    let mut rng = rand::thread_rng();
    for attempt in 1..=max_retries {
        match fetch_json_once(client, url) {
            Ok(json) => return Some(json),
            Err(e) => {
                if attempt == max_retries {
                    println!("요청 최종 실패 ({attempt}/{max_retries}, {url}): {e}");
                    return None;
                }
                let backoff = 2_u64.saturating_pow(attempt).min(15) as f64;
                let wait = backoff + rng.gen_range(0.0..1.0);
                println!("요청 실패 ({attempt}/{max_retries}): {e} -> {wait:.1}초 후 재시도");
                thread::sleep(Duration::from_secs_f64(wait));
            }
        }
    }
    None
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn get_last_round(client: &Client) -> u32 {
    if let Some(data) = request_with_retry(client, BASE_URL, MAX_RETRIES) {
        let last_round = data
            .get("data")
            .and_then(|d| d.get("list"))
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("ltEpsd"))
            .and_then(value_to_string)
            .and_then(|s| s.parse::<u32>().ok());

        if let Some(round) = last_round {
            return round;
        }
        println!("API 응답에 회차 목록이 없어 예상 회차로 대체합니다.");
    } else {
        println!("동행복권 API 조회가 차단되어 날짜 기반 예상 회차를 사용합니다.");
    }

    let estimated = get_estimated_round();
    println!("날짜 기준 예상 회차: {estimated}회");
    estimated
}

fn get_lottery_info(client: &Client, round_number: u32) -> Option<LotteryRecord> {
    let url = format!("{BASE_URL}?srchLtEpsd={round_number}");
    let Some(data) = request_with_retry(client, &url, MAX_RETRIES) else {
        println!("회차 {round_number} 데이터 수신 실패(차단 또는 네트워크 오류)");
        return None;
    };

    let Some(item) = data
        .get("data")
        .and_then(|d| d.get("list"))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
    else {
        println!("회차 {round_number} 데이터가 아직 존재하지 않습니다.");
        return None;
    };

    let numbers: Option<Vec<String>> = (1..=6)
        .map(|i| item.get(format!("tm{i}WnNo")).and_then(value_to_string))
        .collect();

    let bonus = item.get("bnsWnNo").and_then(value_to_string);

    let (Some(numbers), Some(bonus)) = (numbers, bonus) else {
        println!("회차 {round_number} 파싱 중 오류 발생: 필수 번호 필드가 없습니다.");
        return None;
    };

    let prizes: Vec<String> = (1..=5)
        .map(|i| {
            item.get(format!("rnk{i}WnAmt"))
                .and_then(value_to_string)
                .unwrap_or_else(|| "0".to_string())
        })
        .collect();

    Some(LotteryRecord {
        round: round_number,
        numbers,
        bonus,
        prizes,
    })
}

fn load_existing_csv(file_path: &str) -> Result<BTreeMap<u32, LotteryRecord>, csv::Error> {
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
            .get(7)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let prizes: Vec<String> = (8..13)
            .map(|i| {
                row.get(i)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "0".to_string())
            })
            .collect();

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

fn write_to_csv_atomic(
    file_path: &str,
    records: &BTreeMap<u32, LotteryRecord>,
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp_path = format!("{file_path}.tmp");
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

fn determine_round_range(
    existing: &BTreeMap<u32, LotteryRecord>,
    latest_round: u32,
    start_override: Option<u32>,
    end_override: Option<u32>,
    fill_gaps: bool,
) -> (u32, u32) {
    let start = start_override.unwrap_or_else(|| {
        if fill_gaps {
            1
        } else {
            existing
                .keys()
                .next_back()
                .map_or(1, |&max_round| max_round + 1)
        }
    });
    let end = end_override.unwrap_or(latest_round);
    (start, end)
}

fn collect_lottery_data(cfg: &CliConfig) -> Result<usize, Box<dyn std::error::Error>> {
    let mut records = load_existing_csv(&cfg.out_path)?;

    if !records.is_empty() {
        let min_r = records.keys().next().copied().unwrap_or(0);
        let max_r = records.keys().next_back().copied().unwrap_or(0);
        println!(
            "기존 파일 '{}'에서 {}건 로드 완료 ({min_r}회 ~ {max_r}회)",
            cfg.out_path,
            records.len()
        );
    }

    let client = build_client()?;
    warm_up(&client);
    let last_round = get_last_round(&client);
    println!("최근 로또 추첨 회차: {last_round}회");

    let (start_round, end_round) = determine_round_range(
        &records,
        last_round,
        cfg.start_round,
        cfg.end_round,
        cfg.fill_gaps,
    );

    if start_round > end_round {
        println!(
            "이미 최신 회차({end_round}회)까지 모두 저장되어 있습니다. (총 {}건)",
            records.len()
        );
        return Ok(records.len());
    }

    let target_rounds: Vec<u32> = (start_round..=end_round)
        .filter(|r| cfg.overwrite || !records.contains_key(r))
        .collect();

    if target_rounds.is_empty() {
        println!(
            "{start_round}회~{end_round}회 데이터가 이미 모두 존재합니다. (다시 조회하려면 --overwrite 사용)"
        );
        return Ok(records.len());
    }

    println!(
        "{start_round}회부터 {end_round}회까지 누락 회차 {}건 수집을 시작합니다... (저장 위치: '{}')",
        target_rounds.len(),
        cfg.out_path
    );

    let mut rng = rand::thread_rng();
    let mut fetched_count = 0_usize;
    let mut failed_count = 0_usize;
    let mut consecutive_failures = 0_usize;

    for (idx, round) in target_rounds.iter().copied().enumerate() {
        if let Some(record) = get_lottery_info(&client, round) {
            println!(
                "[{}회] ({}/{}) 당첨번호: {:?} + 보너스: {} 수집 완료",
                record.round,
                idx + 1,
                target_rounds.len(),
                record.numbers,
                record.bonus
            );
            records.insert(record.round, record);
            fetched_count += 1;
            consecutive_failures = 0;

            if fetched_count.is_multiple_of(SAVE_EVERY) {
                if let Err(e) = write_to_csv_atomic(&cfg.out_path, &records) {
                    eprintln!("중간 저장 실패: {e}");
                } else {
                    println!(
                        "  -> 중간 저장 완료: 총 {}건 ('{}')",
                        records.len(),
                        cfg.out_path
                    );
                }
            }
        } else {
            println!("[{round}회] 데이터 수집 실패");
            failed_count += 1;
            consecutive_failures += 1;

            if consecutive_failures >= cfg.max_consecutive_failures {
                println!(
                    "연속 {consecutive_failures}회 실패하여 안전하게 중단합니다. 지금까지 수집한 데이터를 저장합니다."
                );
                break;
            }
        }

        if idx + 1 < target_rounds.len() {
            let wait = rng.gen_range(cfg.delay_min..=cfg.delay_max);
            thread::sleep(Duration::from_secs_f64(wait));
        }
    }

    if fetched_count == 0 {
        println!("새로 수집된 데이터가 없습니다. (기존 누적 {}건)", records.len());
        return Ok(records.len());
    }

    if failed_count > 0 {
        println!(
            "일부 회차({failed_count}건)가 누락되었습니다. 다시 실행하면 누락된 회차부터 이어서 수집합니다."
        );
    }

    write_to_csv_atomic(&cfg.out_path, &records)?;
    println!(
        "신규 {fetched_count}건 저장 완료 (누적 총 {}건, '{}')",
        records.len(),
        cfg.out_path
    );
    Ok(records.len())
}

fn main() -> ExitCode {
    let cfg = match parse_args(env::args().skip(1)) {
        Ok(Some(c)) => c,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("인자 오류: {e}");
            return ExitCode::FAILURE;
        }
    };

    // [단계 1] 동행복권 데이터 누적 수집
    let total_rows = if cfg.skip_fetch {
        if !Path::new(&cfg.out_path).exists() {
            eprintln!("데이터 파일을 찾을 수 없습니다: '{}'", cfg.out_path);
            return ExitCode::FAILURE;
        }
        println!("[수집 건너뜀] 기존 CSV('{}')로 바로 학습·예측을 진행합니다.", cfg.out_path);
        match load_existing_csv(&cfg.out_path) {
            Ok(records) => records.len(),
            Err(e) => {
                eprintln!("CSV 파일 로드 중 오류 발생('{}'): {e}", cfg.out_path);
                return ExitCode::FAILURE;
            }
        }
    } else {
        match collect_lottery_data(&cfg) {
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

    // [단계 2] 수집된 CSV 기반 LSTM 학습 및 다음 회차 예측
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record(round: u32) -> LotteryRecord {
        LotteryRecord {
            round,
            numbers: vec![
                "1".into(),
                "2".into(),
                "3".into(),
                "4".into(),
                "5".into(),
                "6".into(),
            ],
            bonus: "7".into(),
            prizes: vec![
                "1000".into(),
                "500".into(),
                "100".into(),
                "50".into(),
                "5".into(),
            ],
        }
    }

    #[test]
    fn round_range_resumes_from_max_existing_round() {
        let mut map = BTreeMap::new();
        assert_eq!(determine_round_range(&map, 1200, None, None, false), (1, 1200));

        map.insert(1254, sample_record(1254));
        map.insert(1255, sample_record(1255));
        assert_eq!(determine_round_range(&map, 1257, None, None, false), (1256, 1257));
        assert_eq!(determine_round_range(&map, 1255, None, None, false), (1256, 1255));
        assert_eq!(determine_round_range(&map, 1257, None, None, true), (1, 1257));
        assert_eq!(determine_round_range(&map, 1257, Some(1), Some(10), false), (1, 10));
    }

    #[test]
    fn parse_args_rejects_nan_delay_values() {
        let nan_min = ["--delay-min", "NaN"].into_iter().map(String::from);
        assert!(parse_args(nan_min).is_err());

        let nan_max = ["--delay-max", "NaN"].into_iter().map(String::from);
        assert!(parse_args(nan_max).is_err());

        let inf_max = ["--delay-max", "inf"].into_iter().map(String::from);
        assert!(parse_args(inf_max).is_err());
    }

    #[test]
    fn csv_atomic_save_and_reload_preserves_sorted_unique_rows() {
        let path = std::env::temp_dir()
            .join(format!("lotto_test_{}.csv", std::process::id()))
            .to_string_lossy()
            .into_owned();

        let mut records = BTreeMap::new();
        records.insert(2, sample_record(2));
        records.insert(1, sample_record(1));

        write_to_csv_atomic(&path, &records).expect("atomic save succeeds");
        let reloaded = load_existing_csv(&path).expect("reload succeeds");
        let _ = fs::remove_file(&path);

        assert_eq!(reloaded.len(), 2);
        let keys: Vec<u32> = reloaded.keys().copied().collect();
        assert_eq!(keys, vec![1, 2]);
        assert_eq!(reloaded[&1], sample_record(1));
    }

    #[test]
    fn parse_args_supports_combined_fetch_and_lstm_flags() {
        let args = vec![
            "--out",
            "custom.csv",
            "--start",
            "10",
            "--end",
            "20",
            "--delay-min",
            "0.2",
            "--delay-max",
            "0.8",
            "--overwrite",
            "--fill-gaps",
            "--max-failures",
            "3",
            "--skip-fetch",
            "--seq-len",
            "5",
            "--epochs",
            "50",
            "--batch-size",
            "32",
            "--patience",
            "10",
            "--val-ratio",
            "0.2",
            "--lr",
            "0.002",
            "--dropout",
            "0.3",
            "--weight-decay",
            "0.005",
            "--grad-clip",
            "1.5",
            "--lr-patience",
            "5",
            "--cv-folds",
            "4",
            "--ma-window",
            "15",
            "--temperature",
            "0.8",
            "--sets",
            "7",
            "--seed",
            "42",
            "--rich-features",
            "--save-model",
            "m.bin",
            "--load-model",
            "m.bin",
            "--predict-only",
            "--svg",
            "out.svg",
        ]
        .into_iter()
        .map(String::from);

        let cfg = parse_args(args).expect("parse ok").expect("not help");
        assert_eq!(cfg.out_path, "custom.csv");
        assert_eq!(cfg.lstm.csv_path, "custom.csv");
        assert_eq!(cfg.start_round, Some(10));
        assert_eq!(cfg.end_round, Some(20));
        assert_eq!(cfg.delay_min, 0.2);
        assert_eq!(cfg.delay_max, 0.8);
        assert!(cfg.overwrite);
        assert!(cfg.fill_gaps);
        assert_eq!(cfg.max_consecutive_failures, 3);
        assert!(cfg.skip_fetch);
        assert!(!cfg.skip_train);
        assert_eq!(cfg.lstm.seq_len, 5);
        assert_eq!(cfg.lstm.epochs, 50);
        assert_eq!(cfg.lstm.batch_size, 32);
        assert_eq!(cfg.lstm.patience, 10);
        assert_eq!(cfg.lstm.val_ratio, 0.2);
        assert!((cfg.lstm.lr - 0.002).abs() < 1e-6);
        assert!((cfg.lstm.dropout - 0.3).abs() < 1e-6);
        assert!((cfg.lstm.weight_decay - 0.005).abs() < 1e-6);
        assert!((cfg.lstm.grad_clip - 1.5).abs() < 1e-6);
        assert_eq!(cfg.lstm.lr_patience, 5);
        assert_eq!(cfg.lstm.cv_folds, 4);
        assert_eq!(cfg.lstm.ma_window, 15);
        assert!((cfg.lstm.temperature - 0.8).abs() < 1e-9);
        assert_eq!(cfg.lstm.recommend_sets, 7);
        assert_eq!(cfg.lstm.seed, Some(42));
        assert!(cfg.lstm.rich_features);
        assert_eq!(cfg.lstm.save_model_path.as_deref(), Some("m.bin"));
        assert_eq!(cfg.lstm.load_model_path.as_deref(), Some("m.bin"));
        assert!(cfg.lstm.predict_only);
        assert_eq!(cfg.lstm.svg_path, "out.svg");
    }

    #[test]
    fn parse_args_rejects_predict_only_without_load_model() {
        let args = ["--predict-only"].into_iter().map(String::from);
        assert!(parse_args(args).is_err());

        let conflict = ["--load-model", "m.bin", "--predict-only", "--skip-train"]
            .into_iter()
            .map(String::from);
        assert!(parse_args(conflict).is_err());
    }

    #[test]
    fn write_to_csv_atomic_cleans_tmp_on_failure() {
        let dir_path = std::env::temp_dir().join(format!("lotto_dir_target_{}", std::process::id()));
        let dir_str = dir_path.to_string_lossy().into_owned();
        let tmp_path = format!("{dir_str}.tmp");
        let _ = fs::remove_dir_all(&dir_path);
        fs::create_dir_all(&dir_path).expect("create target dir");

        let mut records = BTreeMap::new();
        records.insert(1, sample_record(1));

        let res = write_to_csv_atomic(&dir_str, &records);
        let tmp_exists = Path::new(&tmp_path).exists();
        let _ = fs::remove_dir_all(&dir_path);
        let _ = fs::remove_file(&tmp_path);

        assert!(res.is_err(), "renaming file onto directory should fail");
        assert!(!tmp_exists, "temporary file must be cleaned up on failure");
    }
}
