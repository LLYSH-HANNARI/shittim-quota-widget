pub mod antigravity;
pub mod codex;
pub mod deepseek;

use crate::runtime::ledger::StepInput;
use serde::Serialize;

#[derive(Debug, Clone)]
pub enum AdapterEvent {
    Step { step: StepInput, historical: bool },
    TurnRunning { historical: bool },
    TurnIdle { historical: bool },
    TurnError { historical: bool },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepNotifyPayload {
    pub harness: String,
    pub session_id: String,
    #[serde(rename = "step_index")]
    pub step_index: u64,
    #[serde(rename = "created_at")]
    pub created_at: String,
    pub status: String,
    #[serde(rename = "input_tokens")]
    pub input_tokens: Option<u64>,
    #[serde(rename = "cache_read_tokens")]
    pub cache_read_tokens: Option<u64>,
    #[serde(rename = "output_tokens")]
    pub output_tokens: Option<u64>,
    pub historical: bool,
}
