use super::terminal_launch::Mode;
use crate::codex::LiveState;
use serde::Serialize;
use std::collections::VecDeque;
use tauri::ipc::{Channel, InvokeResponseBody};

const HISTORY_BYTES: usize = 256 * 1024;
const READ_BYTES: usize = 48 * 1024;
type TerminalChannel = Channel<InvokeResponseBody>;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TerminalInfo {
    pub id: String,
    pub token: String,
    pub mode: Mode,
}

pub(super) struct TerminalOutput {
    pub info: TerminalInfo,
    pub final_state: Option<LiveState>,
    bytes: VecDeque<u8>,
    end: u64,
    channel: Option<TerminalChannel>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutputPage {
    token: String,
    pub next: u64,
    pub bytes: Vec<u8>,
    pub truncated: bool,
    pub running: bool,
}

impl TerminalOutput {
    pub fn new(info: TerminalInfo, channel: Option<TerminalChannel>) -> Self {
        Self {
            info,
            final_state: None,
            bytes: VecDeque::new(),
            end: 0,
            channel,
        }
    }

    pub fn push(&mut self, bytes: Vec<u8>) {
        self.end += bytes.len() as u64;
        self.bytes.extend(&bytes);
        let drop = self.bytes.len().saturating_sub(HISTORY_BYTES);
        self.bytes.drain(..drop);
        if let Some(output) = &self.channel {
            if output.send(InvokeResponseBody::Raw(bytes)).is_err() {
                self.channel = None;
            }
        }
    }

    pub fn attach(&mut self, channel: TerminalChannel) -> Result<(), String> {
        let history: Vec<_> = self.bytes.iter().copied().collect();
        for chunk in history.chunks(32 * 1024) {
            channel
                .send(InvokeResponseBody::Raw(chunk.to_vec()))
                .map_err(|error| error.to_string())?;
        }
        self.channel = Some(channel);
        Ok(())
    }

    pub fn page(&self, cursor: Option<u64>, running: bool) -> Result<OutputPage, String> {
        let oldest = self.end - self.bytes.len() as u64;
        let truncated = cursor.unwrap_or(0) < oldest;
        let cursor = cursor.unwrap_or(oldest);
        if cursor > self.end {
            return Err("Output cursor is past the end of this terminal generation.".into());
        }
        let start = cursor.max(oldest);
        let bytes: Vec<_> = self
            .bytes
            .iter()
            .skip((start - oldest) as usize)
            .take(READ_BYTES)
            .copied()
            .collect();
        Ok(OutputPage {
            token: self.info.token.clone(),
            next: start + bytes.len() as u64,
            bytes,
            truncated,
            running,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_pages_report_eviction_and_use_byte_offsets() {
        let mut output = TerminalOutput::new(
            TerminalInfo {
                id: "test".into(),
                token: "generation".into(),
                mode: Mode::Shell,
            },
            None,
        );
        output.push(vec![b'a'; HISTORY_BYTES]);
        output.push(vec![b'b'; 500]);
        let page = output.page(Some(0), true).unwrap();
        assert!(page.truncated);
        assert!(page.running);
        assert_eq!(page.next, (500 + READ_BYTES) as u64);
        assert_eq!(page.bytes, vec![b'a'; READ_BYTES]);
        let tail = output.page(Some(HISTORY_BYTES as u64), false).unwrap();
        assert_eq!(tail.bytes, vec![b'b'; 500]);
        assert!(output.page(Some(tail.next + 1), false).is_err());
    }
}
