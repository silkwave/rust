use std::thread;
use std::time::Duration;

use chrono::{Local, NaiveDate};
use rand::Rng;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, CONNECTION, CONTENT_TYPE, HeaderMap, HeaderValue, REFERER, USER_AGENT};
use reqwest::redirect::Policy;
use serde_json::Value;
use thiserror::Error;

const RESULT_PAGE: &str = "https://www.dhlottery.co.kr/lt645/result";
const BASE_URL: &str = "https://www.dhlottery.co.kr/lt645/selectPstLt645Info.do";
const CSV_PATH: &str = "2020-1-25-keras_lstm_lotto_v895_data.csv";
const MAX_RETRIES: u32 = 4;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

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

struct LotteryRecord {
    round: u32,
    numbers: Vec<String>,
    bonus: String,
    prizes: Vec<String>,
}

/// 동행복권 서버 접속용 HTTP 클라이언트(세션 쿠키 및 기본 헤더) 생성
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

/// API 호출 전에 결과 페이지를 먼저 열어 세션 쿠키(JSESSIONID 등)를 발급받는다.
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

/// 로또 1회차(2002-12-07 20:45)를 기준으로 현재 시점의 예상 최신 회차를 계산한다.
fn get_estimated_round() -> u32 {
    let first_draw = NaiveDate::from_ymd_opt(2002, 12, 7)
        .and_then(|d| d.and_hms_opt(20, 45, 0))
        .expect("유효한 1회차 추첨 일시");
    let now = Local::now().naive_local();
    if now < first_draw {
        return 1;
    }
    let weeks = (now - first_draw).num_seconds() / (7 * 24 * 3600);
    (1 + weeks) as u32
}

/// 단일 GET 요청을 수행하고 차단/비정상 응답 여부를 검사한 뒤 JSON으로 파싱한다.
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

/// 짧은 시간 반복 요청 시 errorPage로 차단되므로 지수 백오프로 재시도한다.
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

/// JSON 값(숫자 또는 문자열)을 따옴표 없는 문자열로 변환한다.
fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// 개편된 동행복권 API에서 최신 로또 회차 번호를 가져온다 (차단 시 날짜 기준 자동 계산).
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

/// 특정 회차의 당첨번호와 1~5등 당첨금 정보를 가져온다.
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
        .map(|i| {
            item.get(format!("tm{i}WnNo"))
                .and_then(value_to_string)
        })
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

/// 수집한 데이터를 UTF-8 CSV 파일로 저장한다.
fn write_to_csv(file_path: &str, data: &[LotteryRecord]) -> Result<(), csv::Error> {
    let mut writer = csv::Writer::from_path(file_path)?;
    writer.write_record([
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
    ])?;

    for record in data {
        let round = record.round.to_string();
        let row = std::iter::once(round.as_str())
            .chain(record.numbers.iter().map(String::as_str))
            .chain(std::iter::once(record.bonus.as_str()))
            .chain(record.prizes.iter().map(String::as_str));
        writer.write_record(row)?;
    }

    writer.flush()?;
    println!(
        "총 {}건의 데이터를 '{file_path}' 파일에 저장했습니다.",
        data.len()
    );
    Ok(())
}

fn main() {
    let client = match build_client() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("HTTP 클라이언트 생성 실패: {e}");
            return;
        }
    };

    warm_up(&client);
    let last_round = get_last_round(&client);
    println!("최근 로또 추첨 회차: {last_round}회");

    let start_round = last_round.saturating_sub(1).max(1);
    let end_round = last_round;
    println!("{start_round}회부터 {end_round}회까지 데이터 수집을 시작합니다...");

    let mut rng = rand::thread_rng();
    let mut data = Vec::new();

    for round in start_round..=end_round {
        if let Some(record) = get_lottery_info(&client, round) {
            println!(
                "[{}회] 당첨번호: {:?} + 보너스: {} 수집 완료",
                record.round, record.numbers, record.bonus
            );
            data.push(record);
        } else {
            println!("[{round}회] 데이터 수집 실패");
        }

        thread::sleep(Duration::from_secs_f64(rng.gen_range(0.5..=1.2)));
    }

    if data.is_empty() {
        println!("수집된 데이터가 없습니다. 동행복권 차단 해제 후 다시 실행하세요.");
        return;
    }

    let expected = (end_round - start_round + 1) as usize;
    if data.len() < expected {
        println!(
            "일부 회차({}건)가 누락되었습니다. 차단되었을 수 있습니다.",
            expected - data.len()
        );
    }

    if let Err(e) = write_to_csv(CSV_PATH, &data) {
        eprintln!("CSV 파일에 데이터를 저장하는 중 오류 발생: {e}");
    }
}
