//! 수집과 LSTM 실행 옵션을 한곳에 보관하는 설정 구조체와 기본값입니다.

use crate::lottery::{DEFAULT_CSV_PATH, DEFAULT_MAX_CONSECUTIVE_FAILURES};
use crate::lstm::LstmConfig;

pub(crate) struct CliConfig {
    pub(crate) out_path: String,
    pub(crate) start_round: Option<u32>,
    pub(crate) end_round: Option<u32>,
    pub(crate) delay_min: f64,
    pub(crate) delay_max: f64,
    pub(crate) overwrite: bool,
    pub(crate) fill_gaps: bool,
    pub(crate) max_consecutive_failures: usize,
    pub(crate) skip_fetch: bool,
    pub(crate) skip_train: bool,
    pub(crate) lstm: LstmConfig,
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
