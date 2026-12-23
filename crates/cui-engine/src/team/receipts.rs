//! One record per budgeted advisor attempt. Returned means the transport
//! delivered a response. Only the assignment state denotes an accepted report.
use super::{TeamRun, providers::Reply};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReceiptState {
    Reserved,
    Returned,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TeamReceipt {
    pub task_id: String,
    pub model: String,
    pub state: ReceiptState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effective_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub elapsed_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub queue_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output_bytes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}
impl TeamRun {
    pub(super) fn start_call(&mut self, task_id: &str, model: &str, effort: Option<&str>) -> usize {
        let list = self.receipts.get_or_insert_default();
        let i = list.len();
        list.push(TeamReceipt {
            task_id: task_id.to_owned(),
            model: model.to_owned(),
            state: ReceiptState::Reserved,
            effort: effort.map(str::to_owned),
            effective_effort: None,
            elapsed_ms: None,
            queue_ms: None,
            tokens: None,
            output_bytes: None,
            error: None,
        });
        i
    }
    pub(super) fn finish_call(
        &mut self,
        index: usize,
        elapsed: std::time::Duration,
        reply: &anyhow::Result<Reply>,
    ) {
        let Some(r) = self.receipts.as_mut().and_then(|list| list.get_mut(index)) else {
            return;
        };
        let Ok(data) = reply else {
            r.state = ReceiptState::Failed;
            r.elapsed_ms = elapsed.as_millis().try_into().ok();
            if let Err(err) = reply {
                let msg = super::clipped(&err.to_string(), 160);
                if !msg.is_empty() && super::memory::safe_text(&msg) {
                    r.error = Some(msg);
                }
            }
            return;
        };
        r.state = ReceiptState::Returned;
        r.effective_effort = data.effective_effort.clone();
        r.queue_ms = data.queue_ms.try_into().ok();
        r.elapsed_ms = data.elapsed_ms.try_into().ok();
        r.tokens = data.total_tokens.and_then(|n| n.try_into().ok());
        r.output_bytes = data.text.len().try_into().ok();
    }
}
