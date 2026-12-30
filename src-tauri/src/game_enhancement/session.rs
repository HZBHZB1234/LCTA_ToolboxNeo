use super::*;
use std::{
    os::windows::process::CommandExt,
    process::{Child, Stdio},
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

type Shared = Arc<Mutex<Snapshot>>;
type Reply = SyncSender<Result<Snapshot, String>>;
struct Job {
    trial: Option<practice::Edit>,
    revision: u32,
    cmd: Command,
    reply: Reply,
}
pub(super) struct Session {
    status: Shared,
    queue: SyncSender<Job>,
}
const POLL: Duration = Duration::from_millis(20);
impl Session {
    pub fn start(root: PathBuf) -> Result<Self> {
        ensure!(
            cfg!(feature = "game-enhancement-embedded"),
            "当前构建未嵌入演练组件"
        );
        let status = Arc::new(Mutex::new(Snapshot::loading(
            uuid::Uuid::new_v4().to_string(),
        )));
        let state = status.clone();
        let (queue, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("neo-offline".into())
            .spawn(move || {
                let result = supervise(&root, &state, rx);
                if result.is_err() {
                    let mut s = state.lock().unwrap();
                    let reason = match s.phase {
                        Phase::Loading => "演练组件启动或握手失败",
                        Phase::Stopping => "急停未确认，演练已中断",
                        _ => "演练连接失效，请重新开始",
                    };
                    s.phase = Phase::Fault;
                    s.practice = None;
                    s.error = Some(reason.to_owned());
                    s.seq += 1;
                    drop(s);
                    audit(&root, "fault");
                }
            })?;
        Ok(Self { status, queue })
    }
    pub fn snapshot(&self) -> Snapshot {
        self.status.lock().unwrap().clone()
    }
    pub fn stop(&self, id: &str) -> Result<Snapshot> {
        let mut s = self.status.lock().unwrap();
        ensure!(id == s.session_id, "会话已更换");
        if !s.finished() {
            s.phase = Phase::Stopping;
            s.practice = None;
        }
        Ok(s.clone())
    }
    pub fn submit(
        &self,
        change: Change,
        pause: bool,
    ) -> Result<Receiver<Result<Snapshot, String>>> {
        let s = self.snapshot();
        ensure!(
            s.live() && change.session_id == s.session_id && change.expected_revision == s.revision,
            "会话已变更，请刷新"
        );
        ensure!(change.allowed(&s.options), "参数、操作确认或自检条件不符");
        let (reply, rx) = mpsc::sync_channel(1);
        let cmd = if pause {
            Command::Pause
        } else {
            Command::Apply(change.options)
        };
        self.queue
            .try_send(Job {
                trial: change.trial,
                revision: s.revision,
                cmd,
                reply,
            })
            .map_err(|_| anyhow!("演练繁忙或已结束"))?;
        Ok(rx)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop(&self.snapshot().session_id);
    }
}
pub(super) fn wait_reply(rx: Receiver<Result<Snapshot, String>>) -> Result<Snapshot> {
    rx.recv_timeout(Duration::from_secs(4))
        .context("未收到确认，请刷新状态")?
        .map_err(|s| anyhow!(s))
}

fn supervise(root: &Path, state: &Shared, rx: Receiver<Job>) -> Result<()> {
    // The only child we own is a fresh copy of this program in offline mode.
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg("--game-enhancement-host")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = pump(root, state, &mut child, rx);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "演练退出异常");
    Ok(())
}

fn pump(root: &Path, state: &Shared, child: &mut Child, rx: Receiver<Job>) -> Result<()> {
    let mut writer = child.stdin.take().context("无写端")?;
    let mut reader = child.stdout.take().context("无读端")?;
    let (tx, replies) = mpsc::sync_channel(2);
    thread::spawn(move || {
        while let Ok(snapshot) = receive::<Snapshot>(&mut reader) {
            if tx.send(snapshot).is_err() {
                break;
            }
        }
    });
    let mut last = state.lock().unwrap().clone();
    let mut seq = 0;
    let mut pending: Option<Job> = None;
    let mut heartbeat = Instant::now();
    loop {
        let stop = state.lock().unwrap().phase == Phase::Stopping;
        let cmd = if seq == 0 {
            Command::Hello
        } else if stop {
            Command::Stop
        } else {
            match rx.recv_timeout(POLL) {
                Ok(job) if last.revision == job.revision => {
                    let cmd = job.cmd;
                    pending = Some(job);
                    cmd
                }
                Ok(job) => {
                    let _ = job.reply.send(Err("版本已更换，请刷新".into()));
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= heartbeat => {
                    Command::Heartbeat
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => Command::Stop,
            }
        };
        // A stop may have arrived while recv_timeout was waiting for a job.
        let cmd = if seq > 0 && state.lock().unwrap().phase == Phase::Stopping {
            pending.take();
            Command::Stop
        } else {
            cmd
        };
        seq += 1;
        let stopping = matches!(cmd, Command::Stop);
        send(
            &mut writer,
            &Request {
                abi: ABI,
                session_id: last.session_id.clone(),
                seq,
                revision: last.revision,
                command: cmd,
            },
        )?;
        let deadline = Instant::now() + Duration::from_secs(if seq == 1 { 8 } else { 2 });
        loop {
            ensure!(Instant::now() < deadline, "演练超时");
            // Emergency stop bypasses the ordinary queue and pending reply.
            if !stopping && state.lock().unwrap().phase == Phase::Stopping {
                pending.take();
                break;
            }
            let mut next = match replies.recv_timeout(POLL) {
                Ok(s) => s,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("演练通道已断开"),
            };
            ensure!(next.session_id == last.session_id, "会话不符");
            if stopping && next.seq < seq {
                continue;
            }
            ensure!(
                next.seq == seq
                    && next.options.valid()
                    && next.events >= last.events
                    && next.practice.is_none(),
                "状态无效"
            );
            if stopping {
                ensure!(
                    next.phase == Phase::Inert && next.options == Options::default(),
                    "停止未确认"
                );
                loop {
                    if let Some(status) = child.try_wait()? {
                        ensure!(status.success(), "演练退出异常");
                        break;
                    }
                    ensure!(Instant::now() < deadline, "演练组件未退出");
                    thread::sleep(POLL);
                }
                audit(root, "stopped");
                *state.lock().unwrap() = next;
                return Ok(());
            }
            let expected = match cmd {
                Command::Apply(o) => o,
                Command::Pause => Options::default(),
                _ => last.options,
            };
            ensure!(
                next.live()
                    && next.options == expected
                    && next.revision == last.revision + u32::from(pending.is_some()),
                "回执不符"
            );
            // The fixture ACK is the commit boundary. Keep all practice
            // settings in this supervisor, outside both native protocols.
            next.practice = practice::Practice::after_event(
                last.practice.take(),
                next.options,
                pending.as_mut().and_then(|job| job.trial.take()),
                matches!(cmd, Command::Heartbeat) && next.events > last.events,
            );
            last = next;
            {
                let mut current = state.lock().unwrap();
                if current.phase == Phase::Stopping {
                    pending.take();
                    break;
                }
                *current = last.clone();
            }
            if seq == 1 {
                audit(root, "ready");
            }
            if let Some(job) = pending.take() {
                let _ = job.reply.send(Ok(last.clone()));
                audit(
                    root,
                    if matches!(cmd, Command::Pause) {
                        "paused"
                    } else {
                        "applied"
                    },
                );
            }
            heartbeat = Instant::now() + Duration::from_secs(1);
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_bypasses_full_queue_and_rejects_new_writes() {
        let mut status = Snapshot::loading("test".into());
        status.phase = Phase::Ready;
        let (queue, _rx) = mpsc::sync_channel(1);
        let s = Session {
            queue,
            status: Arc::new(Mutex::new(status)),
        };
        let mut change = Change {
            trial: None,
            session_id: "test".into(),
            expected_revision: 0,
            options: Options::default(),
            confirmed: false,
        };
        let _pending = s.submit(change.clone(), false).unwrap();
        assert!(s.submit(change.clone(), false).is_err());
        assert!(s.stop("other").is_err());
        assert_eq!(s.snapshot().phase, Phase::Ready);
        for _ in 0..2 {
            assert_eq!(s.stop("test").unwrap().phase, Phase::Stopping);
        }
        change.options.self_check = true;
        assert!(s.submit(change, true).is_err());
    }
}
