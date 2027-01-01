use super::{
    environment::{prepare_dll, Game},
    inject, pipe, Error,
};
use neo_game_enhancement::{
    ActiveOptions, ApplyRequest, FeatureId, Feedback, SessionState, Snapshot,
};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::timeout,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Phase {
    #[default]
    NotRunning,
    WaitingConsent,
    WaitingForLoader,
    WaitingForMode,
    Connecting,
    Connected,
    Paused,
    Stopping,
    Stopped,
    Failed,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Session {
    pub phase: Phase,
    pub active: Option<ActiveOptions>,
    pub feedback: Feedback,
    pub error: Option<Error>,
    pub stop_errors: Vec<Error>,
    pub restore_received: bool,
}

impl Session {
    pub fn paused(&self) -> bool {
        self.phase == Phase::Paused
    }

    pub fn clear_feedback(&mut self) {
        self.feedback
            .receipts
            .retain(|key, _| !matches!(key, FeatureId::Security(_)));
        self.feedback.security = Default::default();
    }

    pub fn update(&mut self, snapshot: Snapshot) {
        self.phase = match snapshot.state {
            SessionState::Starting => Phase::Connecting,
            SessionState::Running => Phase::Connected,
            SessionState::Paused => Phase::Paused,
            SessionState::Failed => Phase::Failed,
            SessionState::Stopped => Phase::Stopped,
        };
        self.active =
            matches!(self.phase, Phase::Connected | Phase::Paused).then_some(snapshot.active);
        self.feedback = snapshot.feedback;
        if self.phase == Phase::Failed && self.error.is_none() {
            self.error = Some(Error::new("runtime_failed", "原生会话失败，请检查回执"));
        }
    }

    pub fn fail(&mut self, e: Error) {
        self.phase = Phase::Failed;
        self.active = None;
        self.error = Some(e);
    }
}

pub(super) enum Operation {
    Apply(ApplyRequest),
    Pause(bool),
    Clear,
}

pub(super) struct Request {
    pub op: Operation,
    pub reply: oneshot::Sender<Result<(), Error>>,
}

pub(super) async fn execute(sender: mpsc::Sender<Request>, op: Operation) -> Result<(), Error> {
    let (reply, response) = oneshot::channel();
    sender
        .try_send(Request { op, reply })
        .map_err(|_| Error::new("session_busy", "会话繁忙或已结束，请刷新"))?;
    timeout(Duration::from_secs(7), response)
        .await
        .map_err(|_| {
            Error::new(
                "request_timeout",
                "未收到请求结果，请检查会话，勿重复执行动作",
            )
        })?
        .map_err(|_| Error::not_ready())?
}

pub(super) struct Client {
    name: String,
    pub commands: mpsc::Sender<Request>,
    status: watch::Receiver<Session>,
    stop: oneshot::Sender<bool>,
    cancelled: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

// A timed-out or cancelled blocking task can still finish successfully. Its
// result owns this guard until the pipe takes responsibility for cleanup.
struct Attached(String);
impl Drop for Attached {
    fn drop(&mut self) {
        let _ = inject::signal_stop(&self.0);
    }
}

impl Client {
    pub fn start(game: Game, dll: PathBuf) -> Self {
        let name = format!(r"\\.\pipe\lcta-neo-game-enhancement-{}", game.pid);
        let (commands, rx) = mpsc::channel(1);
        let (stop, mut stopping) = oneshot::channel();
        let (view, status) = watch::channel(Session {
            phase: Phase::Connecting,
            ..Default::default()
        });
        let pipe_name = name.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let worker = tokio::spawn(async move {
            let open = async {
                let pid = game.pid;
                let attach = tokio::task::spawn_blocking(move || {
                    prepare_dll(&dll)?;
                    if cancel.load(Ordering::Acquire) {
                        return Err(Error::new("attach_cancelled", "已取消连接"));
                    }
                    inject::attach(pid, game.created, &game.exe, &dll, &pipe_name, 10000)?
                        .check()?;
                    Ok::<_, Error>(Attached(pipe_name))
                });
                let guard = timeout(Duration::from_secs(12), attach)
                    .await
                    .map_err(|_| Error::new("attach_timeout", "等待原生连接超时"))?
                    .map_err(Error::worker)??;
                pipe::connect(&guard.0, pid).await.map(|peer| (peer, guard))
            };
            let (mut peer, guard) = tokio::select! {
                biased;
                _ = &mut stopping => return,
                result = open => match result {
                    Ok(pair) => pair,
                    Err(e) => {
                        view.send_modify(|s| s.fail(e));
                        return;
                    }
                }
            };
            tokio::select! {
                biased;
                emergency = &mut stopping => {
                    view.send_modify(|s| s.phase = Phase::Stopping);
                    let result = peer.shutdown(emergency.unwrap_or(true), &view).await;
                    view.send_modify(|s| {
                        s.active = None;
                        s.restore_received = matches!(s.phase, Phase::Stopped | Phase::Failed);
                        if let Err(e) = result {
                            s.stop_errors.push(e);
                        }
                    });
                },
                result = peer.drive(&view, rx) => {
                    if let Err(e) = result {
                        view.send_modify(|s| s.fail(e));
                    }
                }
            }
            drop(guard);
        });
        Self {
            name,
            commands,
            status,
            stop,
            cancelled,
            worker,
        }
    }

    pub fn snapshot(&self) -> Session {
        self.status.borrow().clone()
    }

    pub async fn stop(mut self, emergency: bool) -> Session {
        // Out-of-band first, even with a stalled handshake, write or acknowledgement.
        self.cancelled.store(true, Ordering::Release);
        let signal = (!self.worker.is_finished()).then(|| inject::signal_stop(&self.name));
        let _ = self.stop.send(emergency);
        let end = timeout(Duration::from_secs(1), &mut self.worker).await;
        let mut session = self.status.borrow().clone();
        if let Some(Err(e)) = signal {
            session.stop_errors.push(e);
        }
        match end {
            Err(_) => {
                self.worker.abort();
                session
                    .stop_errors
                    .push(Error::new("stop_timeout", "等待原生还原超时"));
            }
            Ok(Err(e)) => session.stop_errors.push(Error::worker(e)),
            Ok(Ok(())) => {}
        }
        session.active = None;
        session.phase = Phase::Stopped;
        session
    }
}
