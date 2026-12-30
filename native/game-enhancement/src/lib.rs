//! Native host for game enhancement protocol v1.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod binding;
pub mod events;
pub mod features;
pub mod hooks;
pub mod members;
pub mod pipe;
pub mod runtime;
pub mod state;

use neo_game_enhancement::PROTOCOL_VERSION;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AttachV1 {
    pub size: u32,
    pub version: u16,
    pub reserved: u16,
    pub host_pid: u32,
    pub timeout_ms: u32,
    pub host_created: u64,
    pub pipe_name: [u16; 192],
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Attached = 0,
    InvalidArgument = 1,
    VersionMismatch = 2,
    InvalidHost = 3,
    Busy = 4,
    StopEventFailed = 5,
    RuntimeUnavailable = 6,
    InitTimeout = 7,
    PipeFailed = 8,
    ThreadFailed = 9,
    Stopped = 10,
    RestoreIncomplete = 11,
    Unsupported = 12,
    InternalError = 13,
}

impl AttachV1 {
    fn validate(&self) -> Result<String, Status> {
        if self.version != PROTOCOL_VERSION {
            return Err(Status::VersionMismatch);
        }
        if self.size as usize != std::mem::size_of::<Self>()
            || self.reserved != 0
            || self.host_pid == 0
            || self.host_created == 0
            || !(1..=120_000).contains(&self.timeout_ms)
        {
            return Err(Status::InvalidArgument);
        }
        let end = self
            .pipe_name
            .iter()
            .position(|&c| c == 0)
            .ok_or(Status::InvalidArgument)?;
        let name =
            String::from_utf16(&self.pipe_name[..end]).map_err(|_| Status::InvalidArgument)?;
        let prefix = format!(r"\\.\pipe\lcta-neo-game-enhancement-{}", std::process::id());
        let suffix = name.strip_prefix(&prefix).ok_or(Status::InvalidArgument)?;
        if !suffix.is_empty()
            && (!suffix.starts_with('-')
                || suffix.len() < 2
                || !suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        {
            return Err(Status::InvalidArgument);
        }
        Ok(name)
    }
}

/// # Safety
/// Pass a readable, immutable V1 record for the duration of this call. Call
/// outside loader lock and keep the library loaded until the worker exits.
#[no_mangle]
pub unsafe extern "system" fn NeoGame_AttachV1(input: *const AttachV1) -> u32 {
    std::panic::catch_unwind(|| {
        if input.is_null() {
            return Status::InvalidArgument;
        }
        // SAFETY: the FFI contract provides the entire record. Copy it now,
        // so no thread retains a caller-owned pointer.
        let args = unsafe { input.read_unaligned() };
        let name = match args.validate() {
            Ok(name) => name,
            Err(err) => return err,
        };
        #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
        {
            match pipe::windows::attach(args, name) {
                Ok(()) => Status::Attached,
                Err(err) => err,
            }
        }
        #[cfg(not(all(windows, target_arch = "x86_64", target_env = "msvc")))]
        {
            let _ = name;
            Status::Unsupported
        }
    })
    .unwrap_or(Status::InternalError) as u32
}
