use super::{
    session::{Operation, Request, Session},
    Error,
};
use neo_game_enhancement::{
    ApplyRequest, Message, OptionsDraft, SecurityOptions, SessionState, Snapshot,
};
use std::{os::windows::io::AsRawHandle, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    sync::{mpsc, watch},
    time::{self, timeout},
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

const LIMIT: usize = 64 * 1024;
const WAIT: Duration = Duration::from_secs(3);

fn protocol(message: impl std::fmt::Display) -> Error {
    Error::new("pipe_protocol", format!("原生协议错误：{message}"))
}

fn io(error: std::io::Error) -> Error {
    Error::new("pipe_io", format!("原生管道读写失败：{error}"))
}

fn timed_out(_: time::error::Elapsed) -> Error {
    Error::new("pipe_timeout", "原生管道响应超时")
}

pub(super) async fn connect(name: &str, pid: u32) -> Result<Peer<NamedPipeClient>, Error> {
    timeout(WAIT, async {
        loop {
            match ClientOptions::new().open(name) {
                Ok(client) => {
                    let mut server = 0;
                    // SAFETY: The client owns the pipe handle and server is a live u32.
                    let ok =
                        unsafe { GetNamedPipeServerProcessId(client.as_raw_handle(), &mut server) };
                    if ok == 0 || server != pid {
                        return Err(protocol("管道服务端与游戏进程不一致"));
                    }
                    return Ok(Peer::new(client));
                }
                Err(e) if matches!(e.raw_os_error(), Some(2 | 231)) => {
                    time::sleep(Duration::from_millis(40)).await
                }
                Err(e) => return Err(io(e)),
            }
        }
    })
    .await
    .map_err(timed_out)?
}

pub(super) struct Peer<S> {
    stream: BufReader<S>,
    partial: Vec<u8>,
    cleared: bool,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Peer<S> {
    pub(super) fn new(stream: S) -> Self {
        Self {
            stream: BufReader::new(stream),
            partial: Vec::new(),
            cleared: false,
        }
    }

    pub(super) async fn send(&mut self, message: Message) -> Result<(), Error> {
        let line = message.to_line().map_err(protocol)?;
        if line.len() > LIMIT {
            return Err(Error::new("frame_too_large", "单条请求不能超过 64 KiB"));
        }
        timeout(WAIT, self.stream.get_mut().write_all(line.as_bytes()))
            .await
            .map_err(timed_out)?
            .map_err(io)
    }

    // Keep partially consumed bytes on the peer when select! services a command
    // or heartbeat. Never allocate an unbounded line on a missing terminator.
    pub(super) async fn read(&mut self) -> Result<Message, Error> {
        loop {
            let buffer = self.stream.fill_buf().await.map_err(io)?;
            if buffer.is_empty() {
                return Err(Error::new("pipe_closed", "原生管道已断开"));
            }
            let end = buffer.iter().position(|b| *b == b'\n');
            let count = end.map_or(buffer.len(), |n| n + 1);
            if self.partial.len() + count > LIMIT {
                return Err(protocol("帧超过 64 KiB"));
            }
            self.partial.extend_from_slice(&buffer[..count]);
            self.stream.consume(count);
            if end.is_some() {
                let frame =
                    Message::from_line(std::str::from_utf8(&self.partial).map_err(protocol)?)
                        .map_err(protocol)?;
                self.partial.clear();
                return Ok(frame);
            }
        }
    }

    fn publish(&mut self, view: &watch::Sender<Session>, snap: Snapshot) -> Result<(), Error> {
        let state = snap.state;
        self.cleared &= snap.active.options.security == SecurityOptions::default();
        view.send_modify(|s| {
            s.update(snap);
            if self.cleared && !matches!(state, SessionState::Stopped | SessionState::Failed) {
                s.clear_feedback();
            }
        });
        match state {
            SessionState::Failed => Err(Error::new("runtime_failed", "原生会话失败，请检查回执")),
            SessionState::Stopped => Err(Error::new("session_stopped", "原生会话已停止")),
            _ => Ok(()),
        }
    }

    async fn handshake(&mut self, view: &watch::Sender<Session>) -> Result<(), Error> {
        self.send(Message::Hello).await?;
        if !matches!(
            self.read().await?,
            Message::Welcome {
                state: SessionState::Running | SessionState::Paused | SessionState::Starting
            }
        ) {
            return Err(protocol("未收到有效握手"));
        }
        self.send(Message::Subscribe).await?;
        let Message::Snapshot(snap) = self.read().await? else {
            return Err(protocol("未收到初始快照"));
        };
        self.publish(view, snap)
    }

    pub(super) async fn drive(
        &mut self,
        view: &watch::Sender<Session>,
        mut commands: mpsc::Receiver<Request>,
    ) -> Result<(), Error> {
        timeout(WAIT, self.handshake(view))
            .await
            .map_err(timed_out)??;
        let mut beats = time::interval(Duration::from_secs(1));
        beats.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        let (mut sent, mut received) = (0, 0);
        loop {
            tokio::select! {
                _ = beats.tick() => {
                    if sent - received >= 3 {
                        return Err(Error::new("heartbeat_timeout", "原生心跳超时"));
                    }
                    sent += 1;
                    self.send(Message::Heartbeat { sequence: sent }).await?;
                }
                frame = self.read() => match frame? {
                    Message::Snapshot(snap) => self.publish(view, snap)?,
                    Message::Heartbeat { sequence } if sequence > received && sequence <= sent => received = sequence,
                    _ => return Err(protocol("意外的推送帧")),
                },
                request = commands.recv() => {
                    let Some(Request { op, reply }) = request else { return Ok(()) };
                    if reply.is_closed() { continue; }
                    let result = timeout(WAIT, self.exchange(view, op, sent, &mut received))
                        .await.map_err(timed_out).and_then(|r| r);
                    // A lost acknowledgement leaves an action's outcome uncertain.
                    // Never replay it or allow a later request to consume its reply.
                    if let Err(e) = &result {
                        if !matches!(e.code, "rejected" | "validation" | "not_ready" | "frame_too_large") {
                            let _ = reply.send(Err(e.clone()));
                            return result;
                        }
                    }
                    let _ = reply.send(result);
                }
            }
        }
    }

    async fn exchange(
        &mut self,
        view: &watch::Sender<Session>,
        op: Operation,
        sent: u64,
        received: &mut u64,
    ) -> Result<(), Error> {
        let mut current = view.borrow().active.ok_or_else(Error::not_ready)?;
        let clear = matches!(op, Operation::Clear);
        let mut acknowledged = false;
        let mut generation = None;
        let mut paused = None;
        match op {
            Operation::Pause(value) => {
                paused = Some(value);
                self.send(Message::Pause { paused: value }).await?;
            }
            Operation::Apply(_) | Operation::Clear => {
                if view.borrow().paused() {
                    return Err(Error::new("not_ready", "会话已暂停，无法应用"));
                }
                let request = if let Operation::Apply(request) = op {
                    request
                } else {
                    ApplyRequest {
                        generation: current
                            .generation
                            .checked_add(1)
                            .ok_or_else(|| protocol("版本号已用尽"))?,
                        confirmed: true,
                        draft: OptionsDraft {
                            security: SecurityOptions::default().into(),
                            ..Default::default()
                        },
                        actions: vec![],
                    }
                };
                current.apply(request.clone()).map_err(Error::validation)?;
                generation = Some(request.generation);
                self.send(Message::Apply(request)).await?;
            }
        }
        loop {
            match self.read().await? {
                Message::Heartbeat { sequence } if sequence > *received && sequence <= sent => {
                    *received = sequence
                }
                Message::Applied { generation: g } if Some(g) == generation && !acknowledged => {
                    acknowledged = true;
                    self.send(Message::Subscribe).await?;
                }
                Message::Rejected {
                    generation: g,
                    errors,
                } if generation.is_none() || Some(g) == generation => {
                    let mut error = Error::validation(errors);
                    error.code = "rejected";
                    error.message = "原生会话拒绝请求，请检查字段和回执".into();
                    return Err(error);
                }
                Message::Snapshot(snap) => {
                    let applied = acknowledged && snap.active == current;
                    let pause_ack = matches!(
                        (paused, snap.state),
                        (Some(true), SessionState::Paused) | (Some(false), SessionState::Running)
                    );
                    if applied && clear {
                        self.cleared = true;
                    }
                    self.publish(view, snap)?;
                    if applied || pause_ack {
                        return Ok(());
                    }
                }
                _ => return Err(protocol("请求和回执不匹配")),
            }
        }
    }

    pub(super) async fn shutdown(
        &mut self,
        emergency: bool,
        view: &watch::Sender<Session>,
    ) -> Result<(), Error> {
        timeout(Duration::from_millis(700), async {
            self.send(if emergency {
                Message::EmergencyStop
            } else {
                Message::Stop
            })
            .await?;
            loop {
                if let Message::Snapshot(snap) = self.read().await? {
                    if matches!(snap.state, SessionState::Stopped | SessionState::Failed) {
                        let failed = snap.state == SessionState::Failed;
                        view.send_modify(|s| s.update(snap));
                        return if failed {
                            Err(Error::new(
                                "restore_incomplete",
                                "原生还原未完成，请检查回执",
                            ))
                        } else {
                            Ok(())
                        };
                    }
                }
            }
        })
        .await
        .map_err(timed_out)?
    }
}
