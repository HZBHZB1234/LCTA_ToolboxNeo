//! The only consumer of the embedded DLL is our own offline child process.
use super::*;
use libloading::os::windows::Library;
use std::{
    io::{self, Read},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    sync::mpsc,
    thread,
    time::Duration,
};

#[cfg(feature = "game-enhancement-embedded")]
const DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/neo_game_native.dll"));
#[cfg(not(feature = "game-enhancement-embedded"))]
const DLL: &[u8] = &[];
const DIGEST: Option<&str> = option_env!("NEO_GAME_DIGEST");
pub fn verify_bundle() -> Result<()> {
    if cfg!(feature = "game-enhancement-embedded") {
        ensure!(
            !DLL.is_empty() && DIGEST == Some(&format!("{:x}", Sha256::digest(DLL))),
            "内嵌组件校验失败"
        );
    }
    Ok(())
}
fn regular(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.file_attributes() & 0x400 == 0,
        "缓存含重解析点"
    );
    Ok(())
}
fn pin(path: &Path) -> Result<fs::File> {
    regular(path)?;
    let mut file = fs::OpenOptions::new().read(true).share_mode(1).open(path)?;
    ensure!(file.metadata()?.len() == DLL.len() as u64, "缓存长度不符");
    let mut bytes = Vec::with_capacity(DLL.len());
    file.read_to_end(&mut bytes)?;
    ensure!(bytes == DLL, "缓存校验失败");
    Ok(file)
}
pub(super) fn prepare(root: &Path) -> Result<(PathBuf, fs::File)> {
    verify_bundle()?;
    ensure!(!DLL.is_empty(), "未嵌入原生组件");
    let mut dir = root.to_path_buf();
    regular(&dir)?;
    for name in [
        "cache",
        "game-enhancement",
        "native",
        DIGEST.context("摘要缺失")?,
    ] {
        dir.push(name);
        if !dir.try_exists()? {
            fs::create_dir(&dir)?;
        }
        regular(&dir)?;
    }
    let path = dir.join("neo_game_native.dll");
    if path.try_exists()? {
        regular(&path)?;
        if let Ok(file) = pin(&path) {
            return Ok((path, file));
        }
    }
    neo_engine::storage::write(&path, DLL)?;
    let file = pin(&path)?;
    Ok((path, file))
}

fn serve(call: Dispatch, instance: u32) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut reader = io::stdin().lock();
        while let Ok(frame) = receive::<Request>(&mut reader) {
            if tx.send(frame).is_err() {
                break;
            }
        }
    });
    let mut out = io::stdout().lock();
    let mut current = Snapshot::loading(String::new());
    loop {
        let msg = rx.recv_timeout(Duration::from_secs(3))?;
        ensure!(
            msg.abi == ABI && current.seq.checked_add(1) == Some(msg.seq),
            "协议或序号不符"
        );
        if current.seq == 0 {
            ensure!(
                matches!(msg.command, Command::Hello)
                    && uuid::Uuid::parse_str(&msg.session_id).is_ok(),
                "握手失败"
            );
            current.session_id = msg.session_id.clone();
        }
        ensure!(msg.session_id == current.session_id, "会话不符");
        let (op, options) = match msg.command {
            Command::Hello if current.seq == 0 => (TICK, current.options),
            Command::Heartbeat => (TICK, current.options),
            Command::Apply(o) if o.valid() => (APPLY, o),
            Command::Pause => (PAUSE, Options::default()),
            Command::Stop => (STOP, Options::default()),
            _ => bail!("无效请求"),
        };
        ensure!(op == STOP || msg.revision == current.revision, "过期请求");
        let reply = call(Input::new(instance, op, current.revision, options));
        ensure!(
            reply.ok == 1
                && reply.state.instance == instance
                && reply.state.op == op
                && reply.state.options() == Some(options),
            "组件拒绝"
        );
        current.seq = msg.seq;
        current.revision = reply.state.revision;
        current.events = reply.events;
        current.options = options;
        current.phase = if op == STOP {
            Phase::Inert
        } else if options == Options::default() {
            Phase::Ready
        } else {
            Phase::Active
        };
        send(&mut out, &current)?;
        if op == STOP {
            return Ok(());
        }
    }
}

pub fn host(root: &Path) -> Result<()> {
    let (path, _guard) = prepare(root)?;
    // The verified handle excludes writes and replacement until after unload.
    // Only the system DLL search directory is needed. No callbacks escape serve.
    let library = unsafe { Library::load_with_flags(path, 0x800) }?;
    let entry = unsafe { library.get::<Entry>(b"NeoGame_StartV1\0")? };
    let instance = std::process::id();
    let call = entry(Start {
        size: std::mem::size_of::<Start>() as u32,
        abi: ABI,
        instance,
    })
    .context("组件不兼容")?;
    let result = serve(call, instance);
    if result.is_err() {
        call(Input::new(instance, STOP, 0, Options::default()));
    }
    result
}
