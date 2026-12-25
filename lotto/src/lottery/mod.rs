//! 동행복권 API 조회, CSV 누적 저장, 수집 흐름을 묶는 모듈입니다.

mod api;
mod collect;
mod csv;

pub(crate) const DEFAULT_CSV_PATH: &str = "lotto.csv";
pub(crate) const DEFAULT_MAX_CONSECUTIVE_FAILURES: usize = 5;
pub(super) const DRAW_NUMBER_COUNT: usize = 6;
pub(super) const BONUS_COLUMN: usize = DRAW_NUMBER_COUNT + 1;
pub(super) const PRIZE_START_COLUMN: usize = BONUS_COLUMN + 1;
pub(super) const PRIZE_COUNT: usize = 5;
pub(super) const DEFAULT_PRIZE_AMOUNT: &str = "0";

pub(crate) use collect::collect_lottery_data;
pub(crate) use csv::count_existing_rows;
