//! Restricted Windows loader adapter. It only injects the verified embedded
//! native host into the process identity captured from the game child that
//! this launcher started; no PID/DLL/path comes from the frontend.
#![cfg(windows)]
use neo_game_enhancement::attach::{
    parse_uuid, AttachPayload, AttachRequestV1, ATTACH_ABI,
};
use neo_game_enhancement::pe::PeImage;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{VirtualAllocEx, VirtualFreeEx};
use windows_sys::Win32::System::ProcessStatus::{EnumProcessModules, GetModuleFileNameExW};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, GetProcessId, GetProcessTimes, OpenProcess,
    QueryFullProcessImageNameW, WaitForSingleObject,
};

const PROCESS_CREATE_THREAD: u32 = 0x0002;
const PROCESS_VM_OPERATION: u32 = 0x0008;
const PROCESS_VM_WRITE: u32 = 0x0020;
const PROCESS_VM_READ: u32 = 0x0010;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const SYNCHRONIZE: u32 = 0x0010_0000;
const INJECT_ACCESS: u32 = PROCESS_CREATE_THREAD
    | PROCESS_VM_OPERATION
    | PROCESS_VM_WRITE
    | PROCESS_VM_READ
    | PROCESS_QUERY_LIMITED_INFORMATION
    | PROCESS_QUERY_INFORMATION
    | SYNCHRONIZE;
const MEM_COMMIT_RESERVE: u32 = 0x0000_1000 | 0x0000_2000;
const MEM_RELEASE: u32 = 0x0000_8000;
const PAGE_READWRITE: u32 = 0x04;

pub struct OwnedHandle(pub HANDLE);
impl OwnedHandle {
    fn raw(&self) -> HANDLE {
        self.0
    }
}
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub creation_time: u64,
    pub image_path: PathBuf,
}

impl ProcessIdentity {
    /// Captures the identity of the child this launcher created and checks it
    /// against the expected canonical executable path.
    pub fn capture(child: &Child, expected_exe: &Path) -> Result<Self, InjectError> {
        Self::capture_pid(child.id(), expected_exe)
    }

    /// Captures identity from a PID our launcher just created. The canonical
    /// image path must equal `expected_exe`.
    pub fn capture_pid(pid: u32, expected_exe: &Path) -> Result<Self, InjectError> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return Err(InjectError::OpenProcess(unsafe { GetLastError() }));
        }
        let handle = OwnedHandle(handle);
        let expected = fs::canonicalize(expected_exe).map_err(|_| InjectError::ExpectedPath)?;
        let actual = query_image_path(handle.raw())?;
        if normalize_process_path(&actual) != normalize_process_path(&expected.to_string_lossy()) {
            return Err(InjectError::IdentityPathMismatch);
        }
        let creation_time = process_creation_time(handle.raw())?;
        Ok(Self {
            pid,
            creation_time,
            image_path: PathBuf::from(normalize_process_path(&actual)),
        })
    }

    /// Re-verifies PID, creation time and executable path before injection so
    /// a recycled PID or replaced process is never targeted.
    pub fn verify(&self, handle: HANDLE) -> Result<(), InjectError> {
        let pid = unsafe { GetProcessId(handle) };
        if pid != self.pid {
            return Err(InjectError::IdentityPidMismatch);
        }
        let creation = process_creation_time(handle)?;
        if creation != self.creation_time {
            return Err(InjectError::IdentityCreationMismatch);
        }
        let actual = query_image_path(handle)?;
        if normalize_process_path(&actual) != normalize_process_path(&self.image_path.to_string_lossy()) {
            return Err(InjectError::IdentityPathMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InjectError {
    OpenProcess(u32),
    ExpectedPath,
    QueryImage(u32),
    ProcessTimes(u32),
    IdentityPidMismatch,
    IdentityCreationMismatch,
    IdentityPathMismatch,
    DllRead,
    DllExportMissing,
    RemoteAlloc(u32),
    RemoteWrite(u32),
    RemoteThread(u32),
    LoadLibraryTimeout,
    LoadLibraryFailed(u32),
    ModuleLookup,
    AttachTimeout,
    AttachRejected(u32),
}

impl InjectError {
    pub fn code(&self) -> &'static str {
        match self {
            InjectError::OpenProcess(_) => "open_process_failed",
            InjectError::ExpectedPath => "expected_path_invalid",
            InjectError::QueryImage(_) => "query_image_failed",
            InjectError::ProcessTimes(_) => "process_times_failed",
            InjectError::IdentityPidMismatch => "identity_pid_mismatch",
            InjectError::IdentityCreationMismatch => "identity_creation_mismatch",
            InjectError::IdentityPathMismatch => "identity_path_mismatch",
            InjectError::DllRead => "native_dll_unreadable",
            InjectError::DllExportMissing => "native_dll_export_missing",
            InjectError::RemoteAlloc(_) => "remote_alloc_failed",
            InjectError::RemoteWrite(_) => "remote_write_failed",
            InjectError::RemoteThread(_) => "remote_thread_failed",
            InjectError::LoadLibraryTimeout => "load_library_timeout",
            InjectError::LoadLibraryFailed(_) => "load_library_failed",
            InjectError::ModuleLookup => "module_lookup_failed",
            InjectError::AttachTimeout => "attach_timeout",
            InjectError::AttachRejected(_) => "attach_rejected",
        }
    }
}

impl std::fmt::Display for InjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InjectError::AttachRejected(code) => write!(f, "attach rejected: {code}"),
            InjectError::OpenProcess(e) | InjectError::RemoteAlloc(e) | InjectError::RemoteWrite(e)
            | InjectError::RemoteThread(e) | InjectError::LoadLibraryFailed(e) => {
                write!(f, "{} ({e})", self.code())
            }
            other => write!(f, "{}", other.code()),
        }
    }
}

impl std::error::Error for InjectError {}

pub fn normalize_process_path(text: &str) -> String {
    let lower = text.replace('/', "\\").to_ascii_lowercase();
    lower
        .strip_prefix(r"\\?\")
        .unwrap_or(&lower)
        .trim_end_matches('\\')
        .to_string()
}

fn query_image_path(handle: HANDLE) -> Result<String, InjectError> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    if ok == 0 {
        return Err(InjectError::QueryImage(unsafe { GetLastError() }));
    }
    String::from_utf16(&buf[..len as usize]).map_err(|_| InjectError::QueryImage(0))
}

fn process_creation_time(handle: HANDLE) -> Result<u64, InjectError> {
    let mut creation: FILETIME = unsafe { std::mem::zeroed() };
    let mut exit: FILETIME = unsafe { std::mem::zeroed() };
    let mut kernel: FILETIME = unsafe { std::mem::zeroed() };
    let mut user: FILETIME = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetProcessTimes(
            handle,
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return Err(InjectError::ProcessTimes(unsafe { GetLastError() }));
    }
    Ok(((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64)
}

pub fn export_rva(bytes: &[u8], name: &str) -> Result<u32, InjectError> {
    let image = PeImage::parse(bytes).map_err(|_| InjectError::DllRead)?;
    let entry = image.export(name).ok_or(InjectError::DllExportMissing)?;
    if entry.forwarder.is_some() || !image.is_executable_rva(entry.rva) {
        return Err(InjectError::DllExportMissing);
    }
    Ok(entry.rva)
}

pub(crate) struct RemoteLayout {
    pub total: usize,
    pub pipe_off: usize,
    pub stop_off: usize,
    pub payload_off: usize,
    pub dll_off: usize,
    pub request_off: usize,
}

fn align8(value: usize) -> usize {
    (value + 7) & !7
}

pub(crate) fn plan_remote_block(
    pipe_bytes: usize,
    stop_bytes: usize,
    payload_len: usize,
    dll_bytes: usize,
) -> RemoteLayout {
    let mut offset = 0usize;
    let pipe_off = offset;
    offset = align8(offset + pipe_bytes.max(2));
    let stop_off = offset;
    offset = align8(offset + stop_bytes.max(2));
    let payload_off = offset;
    offset = align8(offset + payload_len.max(1));
    let dll_off = offset;
    offset = align8(offset + dll_bytes.max(2));
    let request_off = offset;
    offset = align8(offset + std::mem::size_of::<AttachRequestV1>());
    RemoteLayout {
        total: offset.max(1),
        pipe_off,
        stop_off,
        payload_off,
        dll_off,
        request_off,
    }
}

fn remote_write(process: HANDLE, base: usize, offset: usize, bytes: &[u8]) -> Result<(), InjectError> {
    if bytes.is_empty() {
        return Ok(());
    }
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            process,
            (base + offset) as *const c_void,
            bytes.as_ptr() as *const c_void,
            bytes.len(),
            &mut written,
        )
    };
    if ok == 0 || written != bytes.len() {
        return Err(InjectError::RemoteWrite(unsafe { GetLastError() }));
    }
    Ok(())
}

fn create_remote_thread(
    process: HANDLE,
    start: usize,
    parameter: usize,
) -> Result<OwnedHandle, InjectError> {
    if start == 0 {
        return Err(InjectError::RemoteThread(0));
    }
    let start: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(start) };
    let thread = unsafe {
        CreateRemoteThread(
            process,
            std::ptr::null(),
            0,
            Some(start),
            parameter as *const c_void,
            0,
            std::ptr::null_mut(),
        )
    };
    if thread.is_null() {
        return Err(InjectError::RemoteThread(unsafe { GetLastError() }));
    }
    Ok(OwnedHandle(thread))
}

fn wait_remote_thread(
    thread: HANDLE,
    timeout_ms: u32,
    timeout_error: InjectError,
) -> Result<u32, InjectError> {
    let wait = unsafe { WaitForSingleObject(thread, timeout_ms) };
    if wait == WAIT_TIMEOUT {
        return Err(timeout_error);
    }
    if wait != WAIT_OBJECT_0 {
        return Err(InjectError::RemoteThread(unsafe { GetLastError() }));
    }
    let mut exit_code = 0u32;
    if unsafe { GetExitCodeThread(thread, &mut exit_code) } == 0 {
        return Err(InjectError::RemoteThread(unsafe { GetLastError() }));
    }
    Ok(exit_code)
}

/// Finds the loaded module base in the target process. `GetExitCodeThread`
/// only exposes the low 32 bits of LoadLibraryW's HMODULE, so the full base
/// is looked up by module path/name instead.
fn find_remote_module(
    process: HANDLE,
    dll_path: &Path,
) -> Result<usize, InjectError> {
    let mut modules = vec![0usize; 1024];
    let mut needed = 0u32;
    let ok = unsafe {
        EnumProcessModules(
            process,
            modules.as_mut_ptr() as *mut _,
            (modules.len() * std::mem::size_of::<usize>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(InjectError::ModuleLookup);
    }
    let count = ((needed as usize) / std::mem::size_of::<usize>()).min(modules.len());
    let expected = normalize_process_path(&dll_path.to_string_lossy());
    let expected_name = dll_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    for module in modules.into_iter().take(count) {
        if module == 0 {
            continue;
        }
        let mut buf = vec![0u16; 1024];
        let len = unsafe {
            GetModuleFileNameExW(
                process,
                module as *mut c_void,
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        } as usize;
        if len == 0 || len >= buf.len() {
            continue;
        }
        let path = String::from_utf16_lossy(&buf[..len]);
        let normalized = normalize_process_path(&path);
        if normalized == expected {
            return Ok(module);
        }
        if expected_name.ends_with(".dll") {
            let name = normalized.rsplit('\\').next().unwrap_or("");
            if name == expected_name {
                return Ok(module);
            }
        }
    }
    Err(InjectError::ModuleLookup)
}

fn load_library_w_address() -> Result<usize, InjectError> {
    let module_name: Vec<u16> = "kernel32.dll"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let module = unsafe { GetModuleHandleW(module_name.as_ptr()) };
    if module.is_null() {
        return Err(InjectError::RemoteThread(unsafe { GetLastError() }));
    }
    let proc = unsafe { GetProcAddress(module, b"LoadLibraryW\0".as_ptr()) };
    match proc {
        Some(proc) => Ok(proc as usize),
        None => Err(InjectError::RemoteThread(unsafe { GetLastError() })),
    }
}

/// Performs the complete restricted load sequence into the verified target:
/// allocate remote parameter block, load the embedded DLL via LoadLibraryW and
/// invoke `NeoGame_AttachV1`. Remote memory is freed on every completed path;
/// a timed-out remote thread deliberately leaks the block instead of freeing
/// memory a still-running remote thread may read.
pub fn inject_and_attach(
    identity: &ProcessIdentity,
    dll_path: &Path,
    payload: &AttachPayload,
    pipe_name: &str,
    stop_name: &str,
    thread_timeout_ms: u32,
) -> Result<(), InjectError> {
    let dll_bytes = fs::read(dll_path).map_err(|_| InjectError::DllRead)?;
    let attach_rva = export_rva(&dll_bytes, "NeoGame_AttachV1")?;
    let process = unsafe { OpenProcess(INJECT_ACCESS, 0, identity.pid) };
    if process.is_null() {
        return Err(InjectError::OpenProcess(unsafe { GetLastError() }));
    }
    let process = OwnedHandle(process);
    identity.verify(process.raw())?;

    let payload_bytes = payload.encode().map_err(|_| InjectError::DllExportMissing)?;
    let session_bytes = parse_uuid(&payload.session_id).ok_or(InjectError::ExpectedPath)?;
    let pipe_wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let stop_wide: Vec<u16> = stop_name.encode_utf16().chain(std::iter::once(0)).collect();
    let dll_wide: Vec<u16> = dll_path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let pipe_bytes: Vec<u8> = pipe_wide.iter().flat_map(|c| c.to_le_bytes()).collect();
    let stop_bytes: Vec<u8> = stop_wide.iter().flat_map(|c| c.to_le_bytes()).collect();
    let dll_path_bytes: Vec<u8> = dll_wide.iter().flat_map(|c| c.to_le_bytes()).collect();
    let layout = plan_remote_block(
        pipe_bytes.len(),
        stop_bytes.len(),
        payload_bytes.len(),
        dll_path_bytes.len(),
    );
    let remote = unsafe {
        VirtualAllocEx(
            process.raw(),
            std::ptr::null(),
            layout.total,
            MEM_COMMIT_RESERVE,
            PAGE_READWRITE,
        )
    };
    if remote.is_null() {
        return Err(InjectError::RemoteAlloc(unsafe { GetLastError() }));
    }
    let base = remote as usize;
    let free_remote = || unsafe {
        VirtualFreeEx(process.raw(), remote, 0, MEM_RELEASE);
    };
    let prepared = (|| -> Result<(), InjectError> {
        remote_write(process.raw(), base, layout.pipe_off, &pipe_bytes)?;
        remote_write(process.raw(), base, layout.stop_off, &stop_bytes)?;
        remote_write(process.raw(), base, layout.payload_off, &payload_bytes)?;
        remote_write(process.raw(), base, layout.dll_off, &dll_path_bytes)?;
        let request = AttachRequestV1 {
            size: AttachRequestV1::size(),
            abi: ATTACH_ABI,
            session_bytes,
            ticket: 1,
            pipe_name_utf16: (base + layout.pipe_off) as *const u16,
            pipe_name_chars: (pipe_wide.len() - 1) as u32,
            stop_event_utf16: (base + layout.stop_off) as *const u16,
            stop_event_chars: (stop_wide.len() - 1) as u32,
            payload: (base + layout.payload_off) as *const u8,
            payload_len: payload_bytes.len() as u32,
            reserved: 0,
        };
        let request_bytes = unsafe {
            std::slice::from_raw_parts(
                &request as *const AttachRequestV1 as *const u8,
                std::mem::size_of::<AttachRequestV1>(),
            )
        };
        remote_write(process.raw(), base, layout.request_off, request_bytes)?;
        Ok(())
    })();
    if let Err(error) = prepared {
        free_remote();
        return Err(error);
    }

    // 1) LoadLibraryW(dll_path) in the target process.
    let load_address = load_library_w_address()?;
    let loader = create_remote_thread(process.raw(), load_address, base + layout.dll_off);
    let loader = match loader {
        Ok(handle) => handle,
        Err(error) => {
            free_remote();
            return Err(error);
        }
    };
    let loader_exit = match wait_remote_thread(
        loader.raw(),
        thread_timeout_ms,
        InjectError::LoadLibraryTimeout,
    ) {
        Ok(code) => code,
        Err(InjectError::LoadLibraryTimeout) => return Err(InjectError::LoadLibraryTimeout),
        Err(error) => {
            free_remote();
            return Err(error);
        }
    };
    let module_base = match find_remote_module(process.raw(), dll_path) {
        Ok(base) => base,
        Err(_) => {
            free_remote();
            return Err(InjectError::LoadLibraryFailed(loader_exit));
        }
    };

    // 2) Invoke NeoGame_AttachV1(request) in the target process.
    let attach_address = module_base.wrapping_add(attach_rva as usize);
    let caller = match create_remote_thread(
        process.raw(),
        attach_address,
        base + layout.request_off,
    ) {
        Ok(handle) => handle,
        Err(error) => {
            free_remote();
            return Err(error);
        }
    };
    let status = match wait_remote_thread(
        caller.raw(),
        thread_timeout_ms,
        InjectError::AttachTimeout,
    ) {
        Ok(code) => code,
        Err(InjectError::AttachTimeout) => return Err(InjectError::AttachTimeout),
        Err(error) => {
            free_remote();
            return Err(error);
        }
    };
    free_remote();
    if status != 0 {
        return Err(InjectError::AttachRejected(status));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use neo_game_enhancement::resolve::{canonical_names, Strategy, PARSER_VERSION};
    use neo_game_enhancement::attach::{
        pipe_name as make_pipe_name, stop_event_name as make_stop_name, AttachBuildIdentity,
        AttachPayload, ATTACH_SCHEMA,
    };
    use std::collections::BTreeMap;
    use std::process::Command;

    fn child_identity(child: &Child, exe: &Path) -> ProcessIdentity {
        ProcessIdentity::capture(child, exe).unwrap()
    }

    fn ping_process() -> Option<(Child, PathBuf)> {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let ping = Path::new(&root).join("System32").join("PING.EXE");
        if !ping.is_file() {
            return None;
        }
        let child = Command::new(&ping)
            .args(["-n", "20", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        std::thread::sleep(std::time::Duration::from_millis(80));
        Some((child, ping))
    }

    #[test]
    fn layout_is_aligned_and_non_overlapping() {
        let layout = plan_remote_block(16, 24, 10, 40);
        assert_eq!(layout.pipe_off, 0);
        assert_eq!(layout.stop_off % 8, 0);
        assert_eq!(layout.payload_off % 8, 0);
        assert_eq!(layout.dll_off % 8, 0);
        assert_eq!(layout.request_off % 8, 0);
        assert!(layout.pipe_off + 16 <= layout.stop_off);
        assert!(layout.stop_off + 24 <= layout.payload_off);
        assert!(layout.payload_off + 10 <= layout.dll_off);
        assert!(layout.dll_off + 40 <= layout.request_off);
        assert!(layout.request_off + std::mem::size_of::<AttachRequestV1>() <= layout.total);
    }

    #[test]
    fn identity_checks_pid_path_and_creation_time() {
        let Some((mut child, exe)) = ping_process() else {
            eprintln!("ping.exe unavailable; skipping identity test");
            return;
        };
        let identity = child_identity(&child, &exe);
        assert_eq!(identity.pid, child.id());
        let open = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, child.id()) };
        assert!(!open.is_null());
        let handle = OwnedHandle(open);
        identity.verify(handle.raw()).unwrap();
        // Wrong expected path must fail during capture.
        assert!(ProcessIdentity::capture(&child, Path::new(r"C:\Windows\System32\notepad.exe")).is_err());
        // Mutating identity fields catches PID reuse / creation time changes.
        let mut wrong_pid = identity.clone();
        wrong_pid.pid = identity.pid.wrapping_add(1);
        assert_eq!(wrong_pid.verify(handle.raw()), Err(InjectError::IdentityPidMismatch));
        let mut wrong_creation = identity.clone();
        wrong_creation.creation_time ^= 1;
        assert_eq!(
            wrong_creation.verify(handle.raw()),
            Err(InjectError::IdentityCreationMismatch)
        );
        let mut wrong_path = identity.clone();
        wrong_path.image_path = PathBuf::from(r"c:\windows\system32\other.exe");
        assert_eq!(wrong_path.verify(handle.raw()), Err(InjectError::IdentityPathMismatch));
        drop(handle);
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn invalid_dll_fails_load_library_and_leaves_target_alive() {
        let Some((mut child, exe)) = ping_process() else {
            eprintln!("ping.exe unavailable; skipping injection failure test");
            return;
        };
        let identity = child_identity(&child, &exe);
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake.dll");
        fs::write(&fake, b"not a real portable executable").unwrap();
        let id = "55555555-5555-4555-8555-555555555555";
        let payload = dummy_payload(id);
        let pipe = make_pipe_name(id);
        let stop = make_stop_name(id);
        let error = inject_and_attach(&identity, &fake, &payload, &pipe, &stop, 2000).unwrap_err();
        // The non-PE file has no export table; it is rejected before any
        // remote thread, and a valid-looking PE with invalid machine also
        // fails locally. Either way the child must remain alive and untouched.
        assert!(matches!(error, InjectError::DllRead | InjectError::DllExportMissing), "{error:?}");
        assert!(child.try_wait().unwrap().is_none());
        let _ = child.kill();
        let _ = child.wait();
    }

    fn dummy_payload(id: &str) -> AttachPayload {
        let canonical = canonical_names();
        let mut mapping = BTreeMap::new();
        mapping.insert("il2cpp_init".into(), "sym0".into());
        mapping.insert(canonical[1].clone(), "sym1".into());
        AttachPayload {
            schema: ATTACH_SCHEMA,
            session_id: id.into(),
            build: AttachBuildIdentity {
                ga_sha256: "a".repeat(64),
                up_sha256: "b".repeat(64),
                canonical_sha256: "c".repeat(64),
                pairing_digest: "d".repeat(64),
                parser_version: PARSER_VERSION,
                strategy: Strategy::OrderedLea,
                export_count: 251,
                reference_count: 234,
                canonical_count: 234,
            },
            mapping,
            expected_game_dir: r"C:\NoSuchGameDirectory".into(),
            bind_timeout_ms: 1,
            ready_timeout_ms: 1000,
            lease_timeout_ms: 600,
        }
    }

    #[cfg(feature = "game-enhancement-embedded")]
    #[test]
    fn remote_load_and_attach_reject_without_gameassembly_and_rollback() {
        let Some((mut child, exe)) = ping_process() else {
            eprintln!("ping.exe unavailable; skipping remote injection test");
            return;
        };
        let identity = child_identity(&child, &exe);
        let dir = tempfile::tempdir().unwrap();
        let (dll, _guard) = match super::super::host::prepare(dir.path()) {
            Ok(pair) => pair,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        };
        let id = "66666666-6666-4666-8666-666666666666";
        let payload = dummy_payload(id);
        let pipe = make_pipe_name(id);
        let stop = make_stop_name(id);
        let result = inject_and_attach(&identity, &dll, &payload, &pipe, &stop, 3000);
        match result {
            Err(InjectError::AttachRejected(code)) => {
                // Our DLL loaded, ran NeoGame_AttachV1, reported the specific
                // missing GameAssembly error (6) and returned cleanly.
                assert_eq!(code, neo_game_enhancement::attach::ATTACH_ERR_GA_MISSING, "{code}");
            }
            Err(InjectError::LoadLibraryFailed(code)) => {
                // Some hardened environments deny remote LoadLibrary; the
                // target must still be alive and the loader must report it.
                eprintln!("remote LoadLibrary failed with {code}");
            }
            Err(other) => panic!("unexpected injection error: {other:?}"),
            Ok(()) => panic!("dummy process must not accept a game host"),
        }
        assert!(child.try_wait().unwrap().is_none());
        // The target can be retried: remote parameter memory was freed.
        let _ = child.kill();
        let _ = child.wait();
    }
}
