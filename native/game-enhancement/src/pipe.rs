//! Versioned JSON lines. One authenticated connection owns the session.
use crate::{
    events::Event,
    features::Features,
    runtime::{Error, Result},
};
use neo_game_enhancement::{
    ActiveOptions, ApplyRequest, FieldError, Message, SessionState, Snapshot,
};

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
pub(crate) mod windows;

const MAX_LINE: usize = 64 * 1024;

#[derive(Default)]
struct Lines(Vec<u8>);

impl Lines {
    fn push(&mut self, byte: u8) -> Result<Option<Message>> {
        if self.0.len() >= MAX_LINE {
            return Err(Error::StateLimit);
        }
        self.0.push(byte);
        if byte != b'\n' {
            return Ok(None);
        }
        let line = std::str::from_utf8(&self.0).map_err(|_| Error::InvalidArgument)?;
        let message = Message::from_line(line).map_err(|_| Error::InvalidArgument);
        self.0.clear();
        message.map(Some)
    }
}

#[derive(Default, PartialEq, Eq)]
enum Client {
    #[default]
    AwaitHello,
    Connected,
    Subscribed,
}

pub struct Session {
    features: Features,
    state: SessionState,
    active: ActiveOptions,
    client: Client,
}

fn reject(generation: u64, field: &str, message: &str) -> Message {
    Message::Rejected {
        generation,
        errors: vec![FieldError {
            field: field.to_owned(),
            message: message.to_owned(),
        }],
    }
}

impl Session {
    pub fn new(mut features: Features) -> Result<Self> {
        let active = ActiveOptions::default();
        if let Err(error) = features.configure(&active.options) {
            features.stop()?;
            return Err(error);
        }
        features.events().emit(Event::Ready);
        Ok(Self {
            features,
            active,
            state: SessionState::Running,
            client: Client::default(),
        })
    }

    fn snapshot(&self) -> Message {
        Message::Snapshot(Snapshot {
            state: self.state,
            active: self.active,
            feedback: self.features.feedback(),
        })
    }

    fn apply(&mut self, request: ApplyRequest) -> Message {
        let generation = request.generation;
        if self.state != SessionState::Running {
            return reject(generation, "state", "当前会话未运行");
        }
        let mut candidate = self.active;
        let actions = match candidate.apply(request) {
            Ok(actions) => actions,
            Err(errors) => return Message::Rejected { generation, errors },
        };
        let errors = self
            .features
            .validate(&self.active.options, &candidate.options, &actions);
        if !errors.is_empty() {
            return Message::Rejected { generation, errors };
        }

        if candidate.options != self.active.options {
            if let Err(err) = self.features.configure(&candidate.options) {
                // Re-create the previous configuration without replaying actions.
                if self.features.rollback(&self.active.options).is_err() {
                    self.fail();
                    return reject(generation, "draft", Error::RestoreIncomplete.code());
                }
                return reject(generation, "draft", err.code());
            }
        }
        for (index, action) in actions.iter().enumerate() {
            if let Err(err) = self.features.action(action) {
                // Side effects of earlier one-shot actions cannot be rolled back.
                // Fail closed so the same batch cannot accidentally run twice.
                self.fail();
                return reject(generation, &format!("actions[{index}]"), err.code());
            }
        }
        self.active = candidate;
        Message::Applied { generation }
    }

    fn fail(&mut self) {
        self.state = SessionState::Failed;
        let _ = self.features.stop();
    }

    pub fn stop(&mut self) -> Result<()> {
        if self.state == SessionState::Stopped {
            return Ok(());
        }
        let stopped = self.features.stop();
        self.state = if stopped.is_ok() {
            SessionState::Stopped
        } else {
            SessionState::Failed
        };
        stopped
    }

    pub fn receive(&mut self, message: Message) -> Message {
        use Message::*;
        let generation = self.active.generation;
        match message {
            EmergencyStop | Stop => {
                let _ = self.stop();
                self.snapshot()
            }
            Hello => {
                if self.client == Client::AwaitHello {
                    self.client = Client::Connected;
                }
                Welcome { state: self.state }
            }
            message if self.client == Client::AwaitHello => {
                let generation = if let Apply(req) = message {
                    req.generation
                } else {
                    generation
                };
                reject(generation, "message", "请先完成握手")
            }
            Subscribe => {
                self.client = Client::Subscribed;
                self.snapshot()
            }
            Heartbeat { sequence } => Heartbeat { sequence },
            Apply(request) => self.apply(request),
            Pause { paused } => {
                match (self.state, paused) {
                    (SessionState::Running, true) => {
                        if self.features.stop().is_err() {
                            self.state = SessionState::Failed;
                            return reject(generation, "state", Error::RestoreIncomplete.code());
                        }
                        self.state = SessionState::Paused;
                    }
                    (SessionState::Paused, false) => {
                        if let Err(err) = self.features.configure(&self.active.options) {
                            self.fail();
                            return reject(generation, "state", err.code());
                        }
                        self.state = SessionState::Running;
                    }
                    (SessionState::Paused, true) | (SessionState::Running, false) => {}
                    _ => return reject(generation, "state", "当前会话已结束"),
                }
                self.snapshot()
            }
            _ => reject(generation, "message", "不支持的客户端消息"),
        }
    }
}

#[cfg(test)]
mod tests;
