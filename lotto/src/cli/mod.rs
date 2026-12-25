//! CLI 설정, 옵션별 파서, 도움말을 연결하고 외부에서 필요한 API만 공개합니다.

mod config;
mod fetch_options;
mod help;
mod lstm_options;
mod parse;

pub(crate) use config::CliConfig;
pub(crate) use parse::parse_args;
