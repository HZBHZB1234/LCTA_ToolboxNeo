//! Replacement boundary only. This module never opens or changes the game.
//! attach is called once on a blocking worker after consent and image checks.
//! Recheck the expected image and creation FILETIME for game_pid before use.
//! Use the absolute DLL path supplied by the caller. The V1 input is 408 bytes
//! (native/game-enhancement/README.md): size, protocol version, zero reserved,
//! controller PID, timeout_ms (1..=120000), controller creation FILETIME and
//! the NUL-terminated UTF-16 pipe name (192 units). The implementation supplies
//! the controller's own PID/time, bounds the operation, and returns the actual
//! V1 status. Only zero allows the caller to start the pipe handshake.
//! The DLL owns Local\<pipe basename>-stop. signal_stop must only open, set
//! and close that event, without waiting for IPC or creating an event itself.
//! It may race attach. The caller repeats the signal on late success. Keep
//! the module resident for the life of the game, including after disconnect.

use super::Error;
use std::path::Path;

pub(super) struct AttachOutcome(pub u32);

impl AttachOutcome {
    pub fn check(self) -> Result<(), Error> {
        let (code, message) = match self.0 {
            0 => return Ok(()),
            1 => ("invalid_arguments", "原生连接参数错误"),
            2 => ("version_mismatch", "原生协议版本不符"),
            3 => ("invalid_host", "控制端身份无效"),
            4 => ("session_busy", "正在初始化或已有其他会话"),
            5 => ("stop_event_failed", "无法创建停止事件"),
            6 => ("runtime_unavailable", "原生运行时尚不可用"),
            7 => ("init_timeout", "原生运行时初始化超时"),
            8 => ("pipe_failed", "原生管道创建失败"),
            9 => ("thread_failed", "原生控制线程启动失败"),
            10 => ("already_stopped", "原生会话已停止"),
            11 => ("restore_incomplete", "上次还原未完成"),
            12 => ("unsupported_platform", "当前平台不受支持"),
            13 => ("internal_error", "原生运行时内部错误"),
            _ => ("unknown_status", "未知原生状态"),
        };
        let mut error = Error::new(code, format!("{message}（{}）", self.0));
        error.status = Some(self.0);
        Err(error)
    }
}

fn unavailable() -> Error {
    Error::new("inject_unavailable", "当前版本尚未提供原生连接模块")
}

pub(super) fn attach(
    _game_pid: u32,
    _game_created: u64,
    _game_exe: &Path,
    _dll_path: &Path,
    _pipe_name: &str,
    _timeout_ms: u32,
) -> Result<AttachOutcome, Error> {
    Err(unavailable())
}

pub(super) fn signal_stop(_pipe_name: &str) -> Result<(), Error> {
    Err(unavailable())
}
