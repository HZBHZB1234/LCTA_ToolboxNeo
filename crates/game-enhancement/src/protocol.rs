use crate::{ActiveOptions, ApplyRequest, Feedback, FieldError};
use serde::{Deserialize, Serialize};
use serde_json::Result;

pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Starting,
    Running,
    Paused,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub state: SessionState,
    pub active: ActiveOptions,
    pub feedback: Feedback,
}

/// Payload inside a versioned frame. Use to_line/from_line at the pipe boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Message {
    Hello,
    Welcome {
        state: SessionState,
    },
    Subscribe,
    Heartbeat {
        sequence: u64,
    },
    Snapshot(Snapshot),
    Apply(ApplyRequest),
    Applied {
        generation: u64,
    },
    Rejected {
        generation: u64,
        errors: Vec<FieldError>,
    },
    Pause {
        paused: bool,
    },
    Stop,
    EmergencyStop,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<T> {
    version: u16,
    message: T,
}

impl Message {
    /// Encode one compact JSON frame, including the terminating LF.
    pub fn to_line(&self) -> Result<String> {
        let mut line = serde_json::to_string(&Frame {
            version: PROTOCOL_VERSION,
            message: self,
        })?;
        line.push('\n');
        Ok(line)
    }

    /// Accept a single frame with or without its LF/CRLF terminator.
    pub fn from_line(line: &str) -> Result<Self> {
        let body = line
            .strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .unwrap_or(line);
        if body.contains(['\r', '\n']) {
            return Err(serde::de::Error::custom("每行只能包含一条协议消息"));
        }
        let frame: Frame<Self> = serde_json::from_str(body)?;
        if frame.version != PROTOCOL_VERSION {
            return Err(serde::de::Error::custom(format!(
                "不支持的协议版本 {}",
                frame.version
            )));
        }
        Ok(frame.message)
    }
}
