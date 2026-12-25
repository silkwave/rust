//! 기존 회차를 보존하면서 필요한 회차를 조회하고 주기적으로 저장합니다.

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

use rand::Rng;

use crate::cli::CliConfig;

use super::api::{LotteryRecord, build_client, get_last_round, get_lottery_info, warm_up};
use super::csv::{load_existing_csv, write_to_csv_atomic};

const SAVE_EVERY: usize = 10;

// 명시적 시작 회차가 없으면 최신 저장 회차 다음부터 수집하며, --fill-gaps는 1회부터 검사한다.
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

// 기존 회차를 보존하면서 누락 회차를 조회하고, 연속 실패 한도에 도달하면 현재 결과를 저장한다.
pub(crate) fn collect_lottery_data(cfg: &CliConfig) -> Result<usize, Box<dyn std::error::Error>> {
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
        let latest_saved = records.keys().next_back().copied().unwrap_or(0);
        println!(
            "수집 범위({start_round}회~{end_round}회)가 비어 있습니다. 현재 저장된 최신 회차: {latest_saved}회 (총 {}건)",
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

            // 실패 횟수가 아니라 새로 받은 회차 수를 기준으로 중간 저장한다.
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
        println!(
            "새로 수집된 데이터가 없습니다. (기존 누적 {}건)",
            records.len()
        );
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
