//! 동행복권 응답을 요청하고 회차별 당첨 번호와 상금으로 변환합니다.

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

use super::{DEFAULT_PRIZE_AMOUNT, DRAW_NUMBER_COUNT, PRIZE_COUNT};

const RESULT_PAGE: &str = "https://www.dhlottery.co.kr/lt645/result";
const BASE_URL: &str = "https://www.dhlottery.co.kr/lt645/selectPstLt645Info.do";
const MAX_RETRIES: u32 = 4;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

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
pub(super) struct LotteryRecord {
    pub(super) round: u32,
    pub(super) numbers: Vec<String>,
    pub(super) bonus: String,
    pub(super) prizes: Vec<String>,
}

pub(super) fn build_client() -> Result<Client, reqwest::Error> {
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

pub(super) fn warm_up(client: &Client) {
    match client.get(RESULT_PAGE).send() {
        Ok(resp) => {
            if resp.url().as_str().contains("errorPage") {
                println!("경고: 동행복권이 세션 초기화 요청을 차단했습니다. 잠시 후 재시도하세요.");
            }
        }
        Err(e) => {
            println!("세션 초기화 실패(무시하고 진행합니다): {e}");
        }
    }
}

fn get_estimated_round() -> u32 {
    // API가 막혔을 때만 쓰는 날짜 기반 추정치이며 실제 최신 회차 응답을 대체하지 않는다.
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

    // 차단 안내 HTML도 HTTP 200일 수 있어 Content-Type을 확인한 뒤 JSON을 읽는다.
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
                // 지수 대기 시간에 무작위 지연을 더해 반복 요청이 한꺼번에 몰리지 않게 한다.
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

pub(super) fn get_last_round(client: &Client) -> u32 {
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

pub(super) fn get_lottery_info(client: &Client, round_number: u32) -> Option<LotteryRecord> {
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

    // 보너스 번호는 필수지만 API에서 빠진 상금 값은 0으로 기록한다.
    let numbers: Option<Vec<String>> = (1..=DRAW_NUMBER_COUNT)
        .map(|i| item.get(format!("tm{i}WnNo")).and_then(value_to_string))
        .collect();

    let bonus = item.get("bnsWnNo").and_then(value_to_string);

    let (Some(numbers), Some(bonus)) = (numbers, bonus) else {
        println!("회차 {round_number} 파싱 중 오류 발생: 필수 번호 필드가 없습니다.");
        return None;
    };

    let prizes: Vec<String> = (1..=PRIZE_COUNT)
        .map(|i| {
            item.get(format!("rnk{i}WnAmt"))
                .and_then(value_to_string)
                .unwrap_or_else(|| DEFAULT_PRIZE_AMOUNT.to_string())
        })
        .collect();

    Some(LotteryRecord {
        round: round_number,
        numbers,
        bonus,
        prizes,
    })
}
