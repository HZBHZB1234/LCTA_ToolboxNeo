//! Small synchronous-style wrapper around Windows named pipes and the
//! independent stop event. Reads/writes use overlapped I/O with an explicit
//! timeout so a hung peer can never block the host's emergency stop path.
#![cfg(windows)]
use crate::{receive, send, MAX_FRAME};
use serde::{de::DeserializeOwned, Serialize};
use std::io;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn close(handle: HANDLE) {
    if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
        CloseHandle(handle);
    }
}

fn overlapped_call<F>(handle: HANDLE, timeout_ms: u32, start: F) -> io::Result<usize>
where
    F: FnOnce(*mut OVERLAPPED) -> i32,
{
    unsafe {
        let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.hEvent = event;
        let started = start(&mut ov);
        let result = if started != 0 {
            let mut transferred: u32 = 0;
            if GetOverlappedResult(handle, &ov, &mut transferred, 1) != 0 {
                Ok(transferred as usize)
            } else {
                Err(io::Error::last_os_error())
            }
        } else {
            let err = GetLastError();
            if err != ERROR_IO_PENDING {
                Err(io::Error::from_raw_os_error(err as i32))
            } else {
                let wait = WaitForSingleObject(event, timeout_ms);
                if wait == WAIT_TIMEOUT {
                    CancelIoEx(handle, &ov);
                    let mut transferred: u32 = 0;
                    GetOverlappedResult(handle, &ov, &mut transferred, 1);
                    Err(io::Error::new(io::ErrorKind::TimedOut, "pipe io timed out"))
                } else {
                    let mut transferred: u32 = 0;
                    if GetOverlappedResult(handle, &ov, &mut transferred, 1) != 0 {
                        Ok(transferred as usize)
                    } else {
                        Err(io::Error::last_os_error())
                    }
                }
            }
        };
        CloseHandle(event);
        result
    }
}

fn write_all(handle: HANDLE, mut bytes: &[u8], timeout_ms: u32) -> io::Result<()> {
    while !bytes.is_empty() {
        let chunk = &bytes[..bytes.len().min(32 * 1024)];
        let n = overlapped_call(handle, timeout_ms, |ov| unsafe {
            WriteFile(handle, chunk.as_ptr(), chunk.len() as u32, std::ptr::null_mut(), ov)
        })?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "pipe write zero"));
        }
        bytes = &bytes[n..];
    }
    Ok(())
}

fn read_exact(handle: HANDLE, mut out: &mut [u8], timeout_ms: u32) -> io::Result<()> {
    while !out.is_empty() {
        let n = overlapped_call(handle, timeout_ms, |ov| unsafe {
            ReadFile(handle, out.as_mut_ptr(), out.len() as u32, std::ptr::null_mut(), ov)
        })?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "pipe closed"));
        }
        out = &mut out[n..];
    }
    Ok(())
}

fn write_frame<T: Serialize>(handle: HANDLE, frame: &T, timeout_ms: u32) -> io::Result<()> {
    let body = serde_json::to_vec(frame).map_err(|_| io::ErrorKind::InvalidInput)?;
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut wire = Vec::with_capacity(4 + body.len());
    wire.extend_from_slice(&(body.len() as u32).to_le_bytes());
    wire.extend_from_slice(&body);
    // Sanity: the shared framing helpers must accept the same bytes.
    let mut probe = wire.as_slice();
    let _ = receive::<serde_json::Value>(&mut probe);
    write_all(handle, &wire, timeout_ms)
}

fn read_frame<T: DeserializeOwned>(handle: HANDLE, timeout_ms: u32) -> io::Result<T> {
    let mut size = [0u8; 4];
    read_exact(handle, &mut size, timeout_ms)?;
    let len = u32::from_le_bytes(size) as usize;
    if !(1..=MAX_FRAME).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0u8; len];
    read_exact(handle, &mut body, timeout_ms)?;
    serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

pub struct PipeServer {
    handle: HANDLE,
}

impl PipeServer {
    pub fn create(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        Ok(Self { handle })
    }

    /// Waits for one client connection. On timeout the pending connect is
    /// cancelled and the server handle remains usable for a later retry.
    pub fn connect(&self, timeout_ms: u32) -> io::Result<()> {
        unsafe {
            let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            if event.is_null() {
                return Err(last_error());
            }
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = event;
            let started = ConnectNamedPipe(self.handle, &mut ov);
            let result = if started != 0 {
                Ok(())
            } else {
                let err = GetLastError();
                if err == ERROR_PIPE_CONNECTED {
                    Ok(())
                } else if err == ERROR_IO_PENDING {
                    let wait = WaitForSingleObject(event, timeout_ms);
                    if wait == WAIT_TIMEOUT {
                        CancelIoEx(self.handle, &ov);
                        let mut transferred: u32 = 0;
                        GetOverlappedResult(self.handle, &ov, &mut transferred, 1);
                        Err(io::Error::new(io::ErrorKind::TimedOut, "pipe connect timed out"))
                    } else {
                        let mut transferred: u32 = 0;
                        if GetOverlappedResult(self.handle, &ov, &mut transferred, 1) != 0 {
                            Ok(())
                        } else {
                            Err(last_error())
                        }
                    }
                } else {
                    Err(io::Error::from_raw_os_error(err as i32))
                }
            };
            CloseHandle(event);
            result
        }
    }

    pub fn read_frame<T: DeserializeOwned>(&self, timeout_ms: u32) -> io::Result<T> {
        read_frame(self.handle, timeout_ms)
    }
    pub fn write_frame<T: Serialize>(&self, frame: &T, timeout_ms: u32) -> io::Result<()> {
        write_frame(self.handle, frame, timeout_ms)
    }
    pub fn disconnect(&self) {
        unsafe {
            let _ = DisconnectNamedPipe(self.handle);
        }
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        // Do not call DisconnectNamedPipe here: it discards unread data that
        // was already written for the client. Closing the last handle lets
        // the client drain buffered frames before seeing EOF.
        unsafe {
            close(self.handle);
        }
    }
}

pub struct PipeClient {
    handle: HANDLE,
}

impl PipeClient {
    /// Connects to an existing named pipe, retrying while the server instance
    /// is absent or busy until `timeout_ms` elapses.
    pub fn connect(name: &str, timeout_ms: u32) -> io::Result<Self> {
        let name = wide(name);
        let start = std::time::Instant::now();
        let budget = std::time::Duration::from_millis(timeout_ms as u64);
        loop {
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                return Ok(Self { handle });
            }
            let err = unsafe { GetLastError() };
            let now = std::time::Instant::now();
            if now.duration_since(start) >= budget {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            if err == ERROR_PIPE_BUSY {
                let remaining = budget
                    .saturating_sub(now.duration_since(start))
                    .as_millis()
                    .min(u32::MAX as u128) as u32;
                unsafe {
                    windows_sys::Win32::System::Pipes::WaitNamedPipeW(name.as_ptr(), remaining.max(1));
                }
            } else if err == ERROR_FILE_NOT_FOUND {
                std::thread::sleep(std::time::Duration::from_millis(10));
            } else {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        }
    }
    pub fn read_frame<T: DeserializeOwned>(&self, timeout_ms: u32) -> io::Result<T> {
        read_frame(self.handle, timeout_ms)
    }
    pub fn write_frame<T: Serialize>(&self, frame: &T, timeout_ms: u32) -> io::Result<()> {
        write_frame(self.handle, frame, timeout_ms)
    }
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        unsafe {
            close(self.handle);
        }
    }
}

/// Manual-reset stop event, opened by name in both the loader and the game
/// process. `set` can be called even when the control pipe is blocked.
pub struct StopEvent {
    handle: HANDLE,
}

impl StopEvent {
    pub fn create(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(last_error());
        }
        Ok(Self { handle })
    }
    pub fn open(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(last_error());
        }
        Ok(Self { handle })
    }
    pub fn set(&self) -> io::Result<()> {
        if unsafe { SetEvent(self.handle) } == 0 {
            Err(last_error())
        } else {
            Ok(())
        }
    }
    pub fn is_set(&self, timeout_ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.handle, timeout_ms) == 0 }
    }
    pub fn wait(&self, timeout_ms: u32) -> bool {
        self.is_set(timeout_ms)
    }
    pub fn handle(&self) -> HANDLE {
        self.handle
    }
}

impl Drop for StopEvent {
    fn drop(&mut self) {
        unsafe {
            close(self.handle);
        }
    }
}

/// Raw receive/send helpers are re-exported for callers that prefer the
/// shared framing functions over the timeout-aware pipe wrappers.
pub fn frame_bytes(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// Verifies the shared framing helpers round-trip through pipe wrappers.
/// Kept crate-visible for tests that want to avoid spawning a thread.
pub fn _assert_protocol_compat() -> io::Result<()> {
    let mut buf = Vec::new();
    send(&mut buf, &crate::Snapshot::loading("probe".into()))?;
    let _: crate::Snapshot = receive(&mut buf.as_slice())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Request, Snapshot, ABI};

    fn unique_name(tag: &str) -> String {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        format!(
            r"\\.\pipe\neo-ge-test-{}-{}-{}",
            tag,
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        )
    }

    #[test]
    fn server_client_frame_roundtrip_and_timeout() {
        let name = unique_name("roundtrip");
        let server = PipeServer::create(&name).unwrap();
        // Timeout is returned before any client connects, and the server can
        // still accept a later connection.
        assert!(server.connect(20).is_err());
        let client_name = name.clone();
        let client = std::thread::spawn(move || {
            let client = PipeClient::connect(&client_name, 2000).unwrap();
            client
                .write_frame(
                    &Request {
                        abi: ABI,
                        session_id: "test".into(),
                        seq: 1,
                        revision: 0,
                        command: Command::Hello,
                    },
                    2000,
                )
                .unwrap();
            let snap: Snapshot = client.read_frame(2000).unwrap();
            assert_eq!(snap.session_id, "test");
            // The client should notice a vanished server instead of hanging.
            assert!(client.read_frame::<Snapshot>(50).is_err());
        });
        server.connect(2000).unwrap();
        let req: Request = server.read_frame(2000).unwrap();
        assert_eq!(req.abi, ABI);
        assert_eq!(req.seq, 1);
        server
            .write_frame(&Snapshot::loading(req.session_id.clone()), 2000)
            .unwrap();
        drop(server);
        client.join().unwrap();
    }

    #[test]
    fn stop_event_is_independent() {
        let name = format!(
            r"Local\NeoGameEnhancementStopTest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let created = StopEvent::create(&name).unwrap();
        assert!(!created.is_set(0));
        let opened = StopEvent::open(&name).unwrap();
        opened.set().unwrap();
        assert!(created.is_set(100));
    }

    #[test]
    fn protocol_probe() {
        _assert_protocol_compat().unwrap();
    }
}
