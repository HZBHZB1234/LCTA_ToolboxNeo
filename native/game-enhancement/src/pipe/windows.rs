//! Single local client, byte mode and nonblocking I/O. The stop event and
//! host lifetime are checked even when a client never connects or reads.
use super::{Client, Lines, Session, MAX_LINE};
use crate::{
    binding,
    features::{self, Features},
    runtime::Error,
    AttachV1, Status,
};
use neo_game_enhancement::Message;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    sync::{mpsc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{Pipes::*, Threading::*},
};

#[cfg(test)]
mod tests;

struct Worker {
    name: String,
    host_pid: u32,
    created: u64,
    thread: JoinHandle<Status>,
}

enum Host {
    Idle,
    Running(Worker),
    Blocked(Status),
}

static ACTIVE: Mutex<Host> = Mutex::new(Host::Idle);

pub(crate) fn attach(args: AttachV1, name: String) -> Result<(), Status> {
    let mut active = ACTIVE.try_lock().map_err(|_| Status::Busy)?;
    if let Host::Blocked(status) = *active {
        return Err(status);
    }
    if let Host::Running(worker) = &*active {
        if !worker.thread.is_finished() {
            if worker.host_pid == args.host_pid
                && worker.created == args.host_created
                && worker.name == name
            {
                return Ok(());
            }
            return Err(Status::Busy);
        }
        let Host::Running(worker) = std::mem::replace(&mut *active, Host::Idle) else {
            unreachable!()
        };
        let last = worker.thread.join().unwrap_or(Status::InternalError);
        if matches!(last, Status::RestoreIncomplete | Status::InternalError) {
            *active = Host::Blocked(last);
            return Err(last);
        }
    }

    let server = Server::new(&args, &name)?;
    let runtime = binding::bind().map_err(|_| Status::RuntimeUnavailable)?;
    let mut modules = Features::initialize(runtime, Duration::from_millis(args.timeout_ms.into()))
        .map_err(|e| match e {
            Error::InitTimeout => Status::InitTimeout,
            _ => Status::RuntimeUnavailable,
        })?;
    if server.stopping(0) {
        return Err(Status::Stopped);
    }
    features::register(&mut modules).map_err(|_| Status::InternalError)?;
    modules.track_targets();
    let pipe = server.create_pipe(&name)?;
    let (tx, rx) = mpsc::sync_channel(1);
    let thread = thread::Builder::new()
        .name("neo-game-control".into())
        .spawn(move || {
            let mut session = match Session::new(modules) {
                Ok(session) => session,
                Err(Error::RestoreIncomplete) => return Status::RestoreIncomplete,
                Err(_) => return Status::RuntimeUnavailable,
            };
            if tx.send(()).is_err() {
                return Status::ThreadFailed;
            }
            server.serve(&pipe, &mut session)
        })
        .map_err(|_| Status::ThreadFailed)?;
    if rx.recv().is_err() {
        let status = thread.join().unwrap_or(Status::InternalError);
        if matches!(status, Status::RestoreIncomplete | Status::InternalError) {
            *active = Host::Blocked(status);
        }
        return Err(status);
    }
    *active = Host::Running(Worker {
        name,
        host_pid: args.host_pid,
        created: args.host_created,
        thread,
    });
    Ok(())
}

struct Server {
    host: OwnedHandle,
    host_pid: u32,
    stop: OwnedHandle,
    timeout: Duration,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn creation_time(host: HANDLE) -> Option<u64> {
    let mut times = [FILETIME::default(); 4];
    let [created, exit, kernel, user] = &mut times;
    // SAFETY: valid process handle, distinct writable FILETIME records.
    if unsafe { GetProcessTimes(host, created, exit, kernel, user) } == 0 {
        return None;
    }
    Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

impl Server {
    fn new(args: &AttachV1, name: &str) -> Result<Self, Status> {
        let event_name = wide(&format!(r"Local\{}-stop", &name[r"\\.\pipe\".len()..]));
        // SAFETY: no inherited handles, null default security attributes and
        // a live NUL-terminated string. Each successful handle has one owner.
        unsafe {
            let process = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                args.host_pid,
            );
            if process.is_null() {
                return Err(Status::InvalidHost);
            }
            let host = OwnedHandle::from_raw_handle(process);
            if creation_time(process) != Some(args.host_created)
                || WaitForSingleObject(process, 0) != WAIT_TIMEOUT
            {
                return Err(Status::InvalidHost);
            }
            let event = CreateEventW(ptr::null(), 1, 0, event_name.as_ptr());
            if event.is_null() {
                return Err(Status::StopEventFailed);
            }
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let stop = OwnedHandle::from_raw_handle(event);
            if exists {
                return Err(Status::StopEventFailed);
            }
            Ok(Self {
                host,
                host_pid: args.host_pid,
                stop,
                timeout: Duration::from_millis(args.timeout_ms.into()),
            })
        }
    }

    fn create_pipe(&self, name: &str) -> Result<OwnedHandle, Status> {
        let name = wide(name);
        // SAFETY: local NUL-terminated name, non-inheritable handle. No pending
        // overlapped operations can outlive our local read/write buffers.
        unsafe {
            let pipe = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX_LINE as u32,
                MAX_LINE as u32,
                0,
                ptr::null(),
            );
            if pipe == INVALID_HANDLE_VALUE {
                return Err(Status::PipeFailed);
            }
            Ok(OwnedHandle::from_raw_handle(pipe))
        }
    }

    fn stopping(&self, ms: u32) -> bool {
        let handles = [self.stop.as_raw_handle(), self.host.as_raw_handle()];
        // SAFETY: both owned handles remain open throughout this wait.
        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, ms) != WAIT_TIMEOUT }
    }

    fn serve(&self, pipe: &OwnedHandle, session: &mut Session) -> Status {
        let outcome = self.pump(pipe.as_raw_handle(), session);
        if session.stop().is_err() {
            return Status::RestoreIncomplete;
        }
        match outcome {
            Ok(()) => Status::Stopped,
            Err(status) => status,
        }
    }

    fn pump(&self, pipe: HANDLE, session: &mut Session) -> Result<(), Status> {
        let start = Instant::now();
        loop {
            if self.stopping(0) {
                return Ok(());
            }
            if start.elapsed() >= self.timeout {
                return Err(Status::InitTimeout);
            }
            // SAFETY: single-instance PIPE_NOWAIT, synchronous handle.
            if unsafe { ConnectNamedPipe(pipe, ptr::null_mut()) } != 0 {
                break;
            }
            // SAFETY: no intervening Win32 call since ConnectNamedPipe.
            match unsafe { GetLastError() } {
                ERROR_PIPE_CONNECTED => break,
                ERROR_PIPE_LISTENING => {}
                _ => return Err(Status::PipeFailed),
            }
            if self.stopping(10) {
                return Ok(());
            }
        }
        let mut pid = 0;
        // SAFETY: pid is a writable u32 and the connected pipe is still owned.
        if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) } == 0 || pid != self.host_pid {
            return Err(Status::InvalidHost);
        }
        let mut lines = Lines::default();
        let mut buf = [0; 4096];
        let mut last_snapshot = Instant::now();
        loop {
            if self.stopping(0) {
                return Ok(());
            }
            if session.client == Client::AwaitHello && last_snapshot.elapsed() >= self.timeout {
                return Err(Status::InitTimeout);
            }
            let mut count = 0;
            // SAFETY: synchronous operation, writable buffer with given length.
            let read = unsafe {
                ReadFile(
                    pipe,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut count,
                    ptr::null_mut(),
                )
            };
            if read == 0 {
                // SAFETY: inspect ReadFile's error on this thread.
                match unsafe { GetLastError() } {
                    ERROR_NO_DATA => {}
                    ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED => return Ok(()),
                    _ => return Err(Status::PipeFailed),
                }
            }
            for &byte in &buf[..count as usize] {
                let Some(message) = lines.push(byte).map_err(|_| Status::PipeFailed)? else {
                    continue;
                };
                if self.stopping(0) {
                    return Ok(());
                }
                let stop = matches!(message, Message::Stop | Message::EmergencyStop);
                let response = session.receive(message);
                if stop {
                    // Restoration already ran. Never wait for an acknowledgement.
                    let _ = self.send(pipe, response, true);
                    return Ok(());
                }
                self.send(pipe, response, false)?;
            }
            if session.client == Client::Subscribed
                && last_snapshot.elapsed() >= Duration::from_millis(250)
            {
                self.send(pipe, session.snapshot(), false)?;
                last_snapshot = Instant::now();
            }
            if count == 0 && self.stopping(10) {
                return Ok(());
            }
        }
    }

    fn send(&self, pipe: HANDLE, message: Message, final_frame: bool) -> Result<(), Status> {
        let line = message.to_line().map_err(|_| Status::PipeFailed)?;
        if line.len() > MAX_LINE {
            return Err(Status::PipeFailed);
        }
        let start = Instant::now();
        let mut bytes = line.as_bytes();
        while !bytes.is_empty() {
            let mut sent = 0;
            // SAFETY: synchronous, nonblocking byte mode. Handle partial writes.
            if unsafe {
                WriteFile(
                    pipe,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    &mut sent,
                    ptr::null_mut(),
                )
            } == 0
            {
                return Err(Status::PipeFailed);
            }
            bytes = &bytes[sent as usize..];
            if !bytes.is_empty() {
                if final_frame || start.elapsed() >= self.timeout {
                    return Err(Status::PipeFailed);
                }
                if self.stopping(10) {
                    return Err(Status::Stopped);
                }
            }
        }
        Ok(())
    }
}
