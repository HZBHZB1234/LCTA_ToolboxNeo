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
use neo_game_enhancement::PROTOCOL_VERSION;
use std::{
    ffi::{c_void, OsString},
    fs,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        GetLastError, ERROR_BAD_LENGTH, ERROR_FILE_NOT_FOUND, FILETIME, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    System::{
        Diagnostics::{
            Debug::WriteProcessMemory,
            ToolHelp::{
                CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W,
                TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
            },
        },
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        Memory::{
            VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
        },
        Threading::{
            CreateRemoteThread, GetCurrentProcess, GetCurrentProcessId, GetExitCodeThread,
            GetProcessId, GetProcessTimes, OpenEventW, OpenProcess, QueryFullProcessImageNameW,
            SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
        },
    },
};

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

// ---------------------------------------------------------------------------
// V1 contract (native/game-enhancement/README.md)
// ---------------------------------------------------------------------------

const EXPORT_NAME: &str = "NeoGame_AttachV1";
const ATTACH_V1_SIZE: usize = 408;
const PIPE_NAME_UNITS: usize = 192;
const TIMEOUT_MIN_MS: u32 = 1;
const TIMEOUT_MAX_MS: u32 = 120_000;

const PIPE_PREFIX: &str = r"\\.\pipe\";
const STOP_EVENT_PREFIX: &str = r"Local\";
const STOP_EVENT_SUFFIX: &str = "-stop";

#[repr(C)]
struct AttachV1 {
    size: u32,
    version: u16,
    reserved: u16,
    host_pid: u32,
    timeout_ms: u32,
    host_created: u64,
    pipe_name: [u16; PIPE_NAME_UNITS],
}

const OFF_SIZE: usize = std::mem::offset_of!(AttachV1, size);
const OFF_VERSION: usize = std::mem::offset_of!(AttachV1, version);
const OFF_RESERVED: usize = std::mem::offset_of!(AttachV1, reserved);
const OFF_HOST_PID: usize = std::mem::offset_of!(AttachV1, host_pid);
const OFF_TIMEOUT: usize = std::mem::offset_of!(AttachV1, timeout_ms);
const OFF_HOST_CREATED: usize = std::mem::offset_of!(AttachV1, host_created);
const OFF_PIPE_NAME: usize = std::mem::offset_of!(AttachV1, pipe_name);

const _: () = {
    assert!(std::mem::size_of::<AttachV1>() == ATTACH_V1_SIZE);
    assert!(OFF_SIZE == 0);
    assert!(OFF_VERSION == 4);
    assert!(OFF_RESERVED == 6);
    assert!(OFF_HOST_PID == 8);
    assert!(OFF_TIMEOUT == 12);
    assert!(OFF_HOST_CREATED == 16);
    assert!(OFF_PIPE_NAME == 24);
};

// Only the rights needed for query, remote allocation/write and remote threads.
// No SYNCHRONIZE is requested: thread handles returned by CreateRemoteThread are
// waited on directly and the process handle is never waited on.
const PROCESS_CREATE_THREAD: u32 = 0x0002;
const PROCESS_VM_OPERATION: u32 = 0x0008;
const PROCESS_VM_READ: u32 = 0x0010;
const PROCESS_VM_WRITE: u32 = 0x0020;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const INJECT_ACCESS: u32 = PROCESS_CREATE_THREAD
    | PROCESS_VM_OPERATION
    | PROCESS_VM_READ
    | PROCESS_VM_WRITE
    | PROCESS_QUERY_INFORMATION
    | PROCESS_QUERY_LIMITED_INFORMATION;

// Waiting policy. LoadLibraryW normally finishes in milliseconds, so it gets a
// bounded 1..=5 second window independent of the V1 timeout. The V1 call itself
// may legitimately use its whole timeout_ms internally, so it gets that amount
// plus a small grace period. Both waits are always finite.
const LOAD_WAIT_MIN_MS: u32 = 1_000;
const LOAD_WAIT_MAX_MS: u32 = 5_000;
const ATTACH_WAIT_GRACE_MS: u32 = 1_000;
const MODULE_SNAPSHOT_ATTEMPTS: u32 = 5;
const MODULE_SNAPSHOT_RETRY_MS: u64 = 10;

// ---------------------------------------------------------------------------
// Error helpers
//
// Win32/OS failures use status = None and put the OS error in the message.
// Local argument validation uses status = Some(1), matching V1 status 1
// (invalid_arguments), because these checks are the same ones the native V1
// validator would reject.
// ---------------------------------------------------------------------------

fn invalid_argument(message: impl Into<String>) -> Error {
    let mut error = Error::new("invalid_arguments", message);
    error.status = Some(1);
    error
}

fn last_error() -> u32 {
    // SAFETY: GetLastError has no preconditions and must be read immediately
    // after the failed Win32 call on the same thread.
    unsafe { GetLastError() }
}

fn win_error(code: &'static str, context: impl std::fmt::Display, os_error: u32) -> Error {
    let detail = std::io::Error::from_raw_os_error(os_error as i32);
    Error::new(code, format!("{context}：{detail}（错误码 {os_error}）"))
}

// ---------------------------------------------------------------------------
// Pure helpers (unit-tested)
// ---------------------------------------------------------------------------

fn align8(value: usize) -> usize {
    (value + 7) & !7
}

fn pipe_basename(pipe_name: &str) -> Result<&str, Error> {
    if pipe_name.contains('\0') {
        return Err(invalid_argument("管道名称包含非法字符"));
    }
    let basename = pipe_name
        .strip_prefix(PIPE_PREFIX)
        .ok_or_else(|| invalid_argument("管道名称前缀无效"))?;
    if basename.is_empty() {
        return Err(invalid_argument("管道名称不能为空"));
    }
    Ok(basename)
}

fn encode_pipe_name(pipe_name: &str) -> Result<Vec<u16>, Error> {
    let _ = pipe_basename(pipe_name)?;
    let units: Vec<u16> = pipe_name.encode_utf16().collect();
    // The field is [u16; 192] and must contain a NUL terminator, so at most
    // 191 UTF-16 code units fit.
    if units.len() >= PIPE_NAME_UNITS {
        return Err(invalid_argument("管道名称过长"));
    }
    Ok(units)
}

fn validate_timeout(timeout_ms: u32) -> Result<(), Error> {
    if !(TIMEOUT_MIN_MS..=TIMEOUT_MAX_MS).contains(&timeout_ms) {
        return Err(invalid_argument(format!(
            "原生连接超时参数无效（允许 {TIMEOUT_MIN_MS}..={TIMEOUT_MAX_MS} 毫秒）"
        )));
    }
    Ok(())
}

fn stop_event_name(pipe_name: &str) -> Result<String, Error> {
    let _ = encode_pipe_name(pipe_name)?;
    let basename = pipe_basename(pipe_name)?;
    Ok(format!("{STOP_EVENT_PREFIX}{basename}{STOP_EVENT_SUFFIX}"))
}

fn build_attach_v1(
    host_pid: u32,
    host_created: u64,
    timeout_ms: u32,
    pipe_name: &str,
) -> Result<AttachV1, Error> {
    validate_timeout(timeout_ms)?;
    let units = encode_pipe_name(pipe_name)?;
    let mut pipe_name = [0u16; PIPE_NAME_UNITS];
    pipe_name[..units.len()].copy_from_slice(&units);
    Ok(AttachV1 {
        size: ATTACH_V1_SIZE as u32,
        version: PROTOCOL_VERSION,
        reserved: 0,
        host_pid,
        timeout_ms,
        host_created,
        pipe_name,
    })
}

fn encode_attach_v1(params: &AttachV1) -> [u8; ATTACH_V1_SIZE] {
    let mut bytes = [0u8; ATTACH_V1_SIZE];
    bytes[OFF_SIZE..OFF_SIZE + 4].copy_from_slice(&params.size.to_le_bytes());
    bytes[OFF_VERSION..OFF_VERSION + 2].copy_from_slice(&params.version.to_le_bytes());
    bytes[OFF_RESERVED..OFF_RESERVED + 2].copy_from_slice(&params.reserved.to_le_bytes());
    bytes[OFF_HOST_PID..OFF_HOST_PID + 4].copy_from_slice(&params.host_pid.to_le_bytes());
    bytes[OFF_TIMEOUT..OFF_TIMEOUT + 4].copy_from_slice(&params.timeout_ms.to_le_bytes());
    bytes[OFF_HOST_CREATED..OFF_HOST_CREATED + 8]
        .copy_from_slice(&params.host_created.to_le_bytes());
    for (index, unit) in params.pipe_name.iter().enumerate() {
        let start = OFF_PIPE_NAME + index * 2;
        bytes[start..start + 2].copy_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn encode_path_wide(path: &Path) -> Result<Vec<u16>, Error> {
    let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.is_empty() {
        return Err(invalid_argument("原生库路径不能为空"));
    }
    if units.contains(&0) {
        return Err(invalid_argument("原生库路径包含非法字符"));
    }
    if units.len() >= 32_768 {
        return Err(invalid_argument("原生库路径过长"));
    }
    units.push(0);
    Ok(units)
}

fn wide_bytes(units: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(units.len() * 2);
    for unit in units {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

struct RemoteLayout {
    attach_off: usize,
    dll_off: usize,
    total: usize,
}

fn remote_layout(dll_bytes: usize) -> Result<RemoteLayout, Error> {
    if dll_bytes == 0 {
        return Err(invalid_argument("原生库路径为空"));
    }
    let attach_off = 0usize;
    let dll_off = align8(ATTACH_V1_SIZE);
    let total = dll_off
        .checked_add(dll_bytes)
        .filter(|total| *total <= 1 << 20)
        .ok_or_else(|| invalid_argument("原生库路径过长"))?;
    Ok(RemoteLayout {
        attach_off,
        dll_off,
        total,
    })
}

fn load_wait_ms(timeout_ms: u32) -> u32 {
    timeout_ms.clamp(LOAD_WAIT_MIN_MS, LOAD_WAIT_MAX_MS)
}

fn attach_wait_ms(timeout_ms: u32) -> u32 {
    timeout_ms.saturating_add(ATTACH_WAIT_GRACE_MS)
}

fn normalize_path(path: &Path) -> String {
    let lower = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    let text = match lower.strip_prefix(r"\\?\unc\") {
        Some(rest) => format!(r"\\{rest}"),
        None => lower.strip_prefix(r"\\?\").unwrap_or(&lower).to_owned(),
    };
    text.trim_end_matches('\\').to_owned()
}

fn same_path(actual: &Path, expected: &Path) -> bool {
    if normalize_path(actual) == normalize_path(expected) {
        return true;
    }
    let (Some(actual_name), Some(expected_name)) = (actual.file_name(), expected.file_name())
    else {
        return false;
    };
    if !actual_name
        .to_string_lossy()
        .eq_ignore_ascii_case(&expected_name.to_string_lossy())
    {
        return false;
    }
    match (actual.canonicalize(), expected.canonicalize()) {
        (Ok(actual), Ok(expected)) => normalize_path(&actual) == normalize_path(&expected),
        _ => false,
    }
}

fn stop_open_error(os_error: u32) -> Error {
    if os_error == ERROR_FILE_NOT_FOUND {
        Error::new("stop_event_missing", "停止事件尚未创建")
    } else {
        win_error("stop_event_open_failed", "无法打开停止事件", os_error)
    }
}

// ---------------------------------------------------------------------------
// Minimal PE32+ export table parser (only what is needed to locate the export)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeError {
    Malformed,
    MissingExport,
    Forwarded,
    NotExecutable,
}

const PE_MACHINE_AMD64: u16 = 0x8664;
const PE_MAGIC_PE32_PLUS: u16 = 0x20b;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const EXPORT_DIRECTORY_ENTRY: usize = 112;
const EXPORT_DIRECTORY_SIZE: usize = 40;

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

struct PeSection {
    virtual_address: u32,
    span: u32,
    raw_pointer: u32,
    characteristics: u32,
}

fn rva_to_offset(
    image: &[u8],
    sections: &[PeSection],
    size_of_headers: u32,
    rva: u32,
) -> Option<usize> {
    if rva < size_of_headers {
        let offset = rva as usize;
        return (offset < image.len()).then_some(offset);
    }
    for section in sections {
        if rva >= section.virtual_address {
            let delta = rva - section.virtual_address;
            if delta < section.span {
                let offset = section.raw_pointer.checked_add(delta)? as usize;
                if offset < image.len() {
                    return Some(offset);
                }
            }
        }
    }
    None
}

fn parse_export_rva(image: &[u8], export_name: &str) -> Result<u32, PeError> {
    // DOS header: "MZ" and e_lfanew at 0x3c.
    if image.len() < 0x40 || image.first_chunk::<2>() != Some(b"MZ") {
        return Err(PeError::Malformed);
    }
    let pe_offset = read_u32(image, 0x3c).ok_or(PeError::Malformed)? as usize;
    if read_u32(image, pe_offset).ok_or(PeError::Malformed)? != u32::from_le_bytes(*b"PE\0\0") {
        return Err(PeError::Malformed);
    }
    let coff = pe_offset.checked_add(4).ok_or(PeError::Malformed)?;
    if read_u16(image, coff).ok_or(PeError::Malformed)? != PE_MACHINE_AMD64 {
        return Err(PeError::Malformed);
    }
    let section_count = read_u16(image, coff + 2).ok_or(PeError::Malformed)? as usize;
    let optional_size = read_u16(image, coff + 16).ok_or(PeError::Malformed)? as usize;
    if section_count == 0 || section_count > 1024 {
        return Err(PeError::Malformed);
    }
    let optional = coff.checked_add(20).ok_or(PeError::Malformed)?;
    // Need through the first data-directory entry (offset 112 + 8 bytes).
    if optional_size < EXPORT_DIRECTORY_ENTRY + 8 {
        return Err(PeError::Malformed);
    }
    let optional_end = optional.checked_add(optional_size).ok_or(PeError::Malformed)?;
    if optional_end > image.len() {
        return Err(PeError::Malformed);
    }
    if read_u16(image, optional).ok_or(PeError::Malformed)? != PE_MAGIC_PE32_PLUS {
        return Err(PeError::Malformed);
    }
    let size_of_image = read_u32(image, optional + 56).ok_or(PeError::Malformed)?;
    let size_of_headers = read_u32(image, optional + 60).ok_or(PeError::Malformed)?;
    let rva_count = read_u32(image, optional + 108).ok_or(PeError::Malformed)?;
    if rva_count < 1 {
        return Err(PeError::MissingExport);
    }
    let export_rva =
        read_u32(image, optional + EXPORT_DIRECTORY_ENTRY).ok_or(PeError::Malformed)?;
    let export_size =
        read_u32(image, optional + EXPORT_DIRECTORY_ENTRY + 4).ok_or(PeError::Malformed)?;
    if export_rva == 0 || export_size == 0 {
        return Err(PeError::MissingExport);
    }
    if export_rva >= size_of_image {
        return Err(PeError::Malformed);
    }

    // Section table.
    let section_bytes = section_count.checked_mul(40).ok_or(PeError::Malformed)?;
    let section_end = optional_end
        .checked_add(section_bytes)
        .ok_or(PeError::Malformed)?;
    if section_end > image.len() {
        return Err(PeError::Malformed);
    }
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let offset = optional_end + index * 40;
        let virtual_size = read_u32(image, offset + 8).ok_or(PeError::Malformed)?;
        let virtual_address = read_u32(image, offset + 12).ok_or(PeError::Malformed)?;
        let raw_size = read_u32(image, offset + 16).ok_or(PeError::Malformed)?;
        let raw_pointer = read_u32(image, offset + 20).ok_or(PeError::Malformed)?;
        let characteristics = read_u32(image, offset + 36).ok_or(PeError::Malformed)?;
        sections.push(PeSection {
            virtual_address,
            span: virtual_size.max(raw_size),
            raw_pointer,
            characteristics,
        });
    }

    let directory = rva_to_offset(image, &sections, size_of_headers, export_rva)
        .ok_or(PeError::Malformed)?;
    if directory
        .checked_add(EXPORT_DIRECTORY_SIZE)
        .ok_or(PeError::Malformed)?
        > image.len()
    {
        return Err(PeError::Malformed);
    }
    let function_count = read_u32(image, directory + 20).ok_or(PeError::Malformed)?;
    let name_count = read_u32(image, directory + 24).ok_or(PeError::Malformed)?;
    let functions_rva = read_u32(image, directory + 28).ok_or(PeError::Malformed)?;
    let names_rva = read_u32(image, directory + 32).ok_or(PeError::Malformed)?;
    let ordinals_rva = read_u32(image, directory + 36).ok_or(PeError::Malformed)?;
    if function_count == 0 || name_count == 0 {
        return Err(PeError::MissingExport);
    }
    const MAX_EXPORT_COUNT: u32 = 1_000_000;
    if function_count > MAX_EXPORT_COUNT || name_count > MAX_EXPORT_COUNT {
        return Err(PeError::Malformed);
    }
    let functions = rva_to_offset(image, &sections, size_of_headers, functions_rva)
        .ok_or(PeError::Malformed)?;
    let names = rva_to_offset(image, &sections, size_of_headers, names_rva)
        .ok_or(PeError::Malformed)?;
    let ordinals = rva_to_offset(image, &sections, size_of_headers, ordinals_rva)
        .ok_or(PeError::Malformed)?;

    let functions_bytes = (function_count as usize)
        .checked_mul(4)
        .ok_or(PeError::Malformed)?;
    let names_bytes = (name_count as usize)
        .checked_mul(4)
        .ok_or(PeError::Malformed)?;
    let ordinals_bytes = (name_count as usize)
        .checked_mul(2)
        .ok_or(PeError::Malformed)?;
    for (table, length) in [
        (functions, functions_bytes),
        (names, names_bytes),
        (ordinals, ordinals_bytes),
    ] {
        if table.checked_add(length).ok_or(PeError::Malformed)? > image.len() {
            return Err(PeError::Malformed);
        }
    }

    let wanted = export_name.as_bytes();
    for index in 0..name_count as usize {
        let name_rva = read_u32(image, names + index * 4).ok_or(PeError::Malformed)?;
        if name_rva == 0 {
            continue;
        }
        let name_offset = rva_to_offset(image, &sections, size_of_headers, name_rva)
            .ok_or(PeError::Malformed)?;
        let tail = &image[name_offset..];
        let name_length = tail.iter().position(|byte| *byte == 0).ok_or(PeError::Malformed)?;
        if &tail[..name_length] != wanted {
            continue;
        }
        let ordinal = read_u16(image, ordinals + index * 2).ok_or(PeError::Malformed)? as usize;
        if ordinal >= function_count as usize {
            return Err(PeError::Malformed);
        }
        let function_rva =
            read_u32(image, functions + ordinal * 4).ok_or(PeError::Malformed)?;
        if function_rva == 0 || function_rva >= size_of_image {
            return Err(PeError::Malformed);
        }
        // An export RVA pointing inside the export directory is a forwarder.
        if function_rva >= export_rva && function_rva - export_rva < export_size {
            return Err(PeError::Forwarded);
        }
        let is_executable = sections.iter().any(|section| {
            function_rva >= section.virtual_address
                && function_rva - section.virtual_address < section.span
                && section.characteristics & IMAGE_SCN_MEM_EXECUTE != 0
        });
        if !is_executable {
            return Err(PeError::NotExecutable);
        }
        if rva_to_offset(image, &sections, size_of_headers, function_rva).is_none() {
            return Err(PeError::Malformed);
        }
        return Ok(function_rva);
    }
    Err(PeError::MissingExport)
}

fn pe_error(error: PeError) -> Error {
    match error {
        PeError::Malformed => Error::new("native_dll_invalid", "原生库文件格式无效或已损坏"),
        PeError::MissingExport => Error::new(
            "native_dll_export_missing",
            format!("原生库缺少导出函数 {EXPORT_NAME}"),
        ),
        PeError::Forwarded => Error::new(
            "native_dll_export_missing",
            format!("原生库导出函数 {EXPORT_NAME} 为转发导出"),
        ),
        PeError::NotExecutable => Error::new(
            "native_dll_export_missing",
            format!("原生库导出函数 {EXPORT_NAME} 不在可执行节"),
        ),
    }
}

// ---------------------------------------------------------------------------
// Win32 process helpers
// ---------------------------------------------------------------------------

fn current_process_id() -> u32 {
    // SAFETY: GetCurrentProcessId has no preconditions.
    unsafe { GetCurrentProcessId() }
}

fn process_creation_time(handle: HANDLE) -> Result<u64, u32> {
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: handle is a valid process handle owned by the caller and all
    // four FILETIME outputs are distinct writable locals.
    let ok = unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return Err(last_error());
    }
    Ok((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn current_process_creation_time() -> Result<u64, Error> {
    // SAFETY: GetCurrentProcess returns the current process pseudo-handle.
    let handle = unsafe { GetCurrentProcess() };
    process_creation_time(handle).map_err(|os_error| {
        win_error("host_process_times_failed", "无法读取当前进程创建时间", os_error)
    })
}

fn query_image_path(process: HANDLE) -> Result<PathBuf, Error> {
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    // SAFETY: process is a valid handle and buffer/length describe a writable
    // UTF-16 buffer owned by this call.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
    if ok == 0 {
        return Err(win_error(
            "query_image_failed",
            "无法读取目标进程可执行文件路径",
            last_error(),
        ));
    }
    let length = length as usize;
    if length == 0 || length > buffer.len() {
        return Err(Error::new(
            "query_image_failed",
            "目标进程可执行文件路径无效",
        ));
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..length])))
}

fn verify_target(
    process: HANDLE,
    game_pid: u32,
    game_created: u64,
    game_exe: &Path,
) -> Result<(), Error> {
    // SAFETY: process is a valid handle with query rights.
    let pid = unsafe { GetProcessId(process) };
    if pid != game_pid {
        return Err(Error::new(
            "identity_pid_mismatch",
            format!("目标进程 PID 不符（期望 {game_pid}，实际 {pid}）"),
        ));
    }
    // All checks below are on the exact handle later used for remote writes
    // and thread creation, so a recycled PID can never be targeted.
    let actual = query_image_path(process)?;
    if !same_path(&actual, game_exe) {
        return Err(Error::new(
            "identity_path_mismatch",
            format!(
                "目标进程可执行文件路径不符：{}",
                actual.to_string_lossy()
            ),
        ));
    }
    let created = process_creation_time(process).map_err(|os_error| {
        win_error("process_times_failed", "无法读取目标进程创建时间", os_error)
    })?;
    if created != game_created {
        return Err(Error::new(
            "identity_creation_mismatch",
            "目标进程创建时间不符，可能已发生 PID 复用",
        ));
    }
    Ok(())
}

fn load_library_w_address() -> Result<usize, Error> {
    let module_name: Vec<u16> = "kernel32.dll"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: module_name is a NUL-terminated UTF-16 literal.
    let module = unsafe { GetModuleHandleW(module_name.as_ptr()) };
    if module.is_null() {
        return Err(win_error(
            "loader_lookup_failed",
            "无法获取 kernel32.dll 模块句柄",
            last_error(),
        ));
    }
    // SAFETY: "LoadLibraryW\0" is a NUL-terminated ANSI export name.
    let procedure = unsafe { GetProcAddress(module, b"LoadLibraryW\0".as_ptr()) };
    match procedure {
        Some(procedure) => Ok(procedure as usize),
        None => Err(win_error(
            "loader_lookup_failed",
            "无法解析 LoadLibraryW 地址",
            last_error(),
        )),
    }
}

fn wide_field(units: &[u16]) -> OsString {
    let length = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    OsString::from_wide(&units[..length])
}

fn open_module_snapshot(game_pid: u32) -> Result<OwnedHandle, Error> {
    let mut last = 0;
    for attempt in 0..MODULE_SNAPSHOT_ATTEMPTS {
        // SAFETY: pid was validated by the caller; no handles are inherited.
        let raw = unsafe {
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, game_pid)
        };
        if raw != INVALID_HANDLE_VALUE && !raw.is_null() {
            // SAFETY: Toolhelp returned a new owned handle.
            return Ok(unsafe { OwnedHandle::from_raw_handle(raw) });
        }
        last = last_error();
        if last != ERROR_BAD_LENGTH || attempt + 1 == MODULE_SNAPSHOT_ATTEMPTS {
            break;
        }
        std::thread::sleep(Duration::from_millis(MODULE_SNAPSHOT_RETRY_MS));
    }
    Err(win_error(
        "module_lookup_failed",
        "无法枚举目标进程模块",
        last,
    ))
}

fn find_module_base(game_pid: u32, dll_path: &Path) -> Result<Option<usize>, Error> {
    let snapshot = open_module_snapshot(game_pid)?;
    let mut entry = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: snapshot is a live handle and entry is correctly sized/writable.
    if unsafe { Module32FirstW(snapshot.as_raw_handle(), &mut entry) } == 0 {
        return Err(win_error(
            "module_lookup_failed",
            "无法读取目标进程模块列表",
            last_error(),
        ));
    }
    loop {
        let base = entry.modBaseAddr as usize;
        if base != 0 {
            let module_path = PathBuf::from(wide_field(&entry.szExePath));
            if same_path(&module_path, dll_path) {
                return Ok(Some(base));
            }
        }
        // SAFETY: snapshot and entry remain valid across enumeration.
        if unsafe { Module32NextW(snapshot.as_raw_handle(), &mut entry) } == 0 {
            break;
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Remote memory, threads and waits
// ---------------------------------------------------------------------------

struct RemoteBlock {
    process: HANDLE,
    base: *mut c_void,
    armed: bool,
}

impl RemoteBlock {
    fn allocate(process: HANDLE, layout: &RemoteLayout) -> Result<Self, Error> {
        // SAFETY: process is a valid target handle with VM_OPERATION/WRITE.
        let base = unsafe {
            VirtualAllocEx(
                process,
                ptr::null(),
                layout.total,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if base.is_null() {
            return Err(win_error(
                "remote_alloc_failed",
                "无法在目标进程分配参数内存",
                last_error(),
            ));
        }
        Ok(Self {
            process,
            base,
            armed: true,
        })
    }

    fn write(&self, offset: usize, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        let address = (self.base as usize)
            .checked_add(offset)
            .ok_or_else(|| Error::new("remote_write_failed", "目标进程参数地址无效"))?;
        let mut written = 0usize;
        // SAFETY: address points inside the block allocated in `self.process`;
        // bytes is a live readable local slice.
        let ok = unsafe {
            WriteProcessMemory(
                self.process,
                address as *const c_void,
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                &mut written,
            )
        };
        if ok == 0 || written != bytes.len() {
            let os_error = last_error();
            return Err(win_error(
                "remote_write_failed",
                format!("无法写入目标进程参数内存（{written}/{} 字节）", bytes.len()),
                os_error,
            ));
        }
        Ok(())
    }

    fn ptr(&self, offset: usize) -> *mut c_void {
        (self.base as usize).wrapping_add(offset) as *mut c_void
    }

    // A timed-out remote thread may still read the parameter block. Deliberately
    // leak this small block instead of freeing memory under a running thread.
    fn defuse(mut self) {
        self.armed = false;
    }
}

impl Drop for RemoteBlock {
    fn drop(&mut self) {
        if self.armed {
            // SAFETY: base came from VirtualAllocEx in `self.process` and the
            // guard only drops after every remote thread using it has exited.
            unsafe {
                VirtualFreeEx(self.process, self.base, 0, MEM_RELEASE);
            }
        }
    }
}

fn create_remote_thread(
    process: HANDLE,
    start: usize,
    parameter: *mut c_void,
) -> Result<OwnedHandle, Error> {
    if start == 0 {
        return Err(Error::new("remote_thread_failed", "远程线程入口地址无效"));
    }
    let start: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(start) };
    // SAFETY: process is a verified target handle with CREATE_THREAD rights;
    // parameter points into the live RemoteBlock owned by the caller.
    let raw = unsafe {
        CreateRemoteThread(
            process,
            ptr::null(),
            0,
            Some(start),
            parameter as *const c_void,
            0,
            ptr::null_mut(),
        )
    };
    if raw.is_null() {
        return Err(win_error(
            "remote_thread_failed",
            "无法在目标进程创建线程",
            last_error(),
        ));
    }
    // SAFETY: CreateRemoteThread returned a new owned handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

enum WaitOutcome {
    Exited(u32),
    TimedOut,
    Failed(u32),
}

fn wait_thread(thread: HANDLE, timeout_ms: u32) -> WaitOutcome {
    // SAFETY: thread is a live handle owned by the caller for this wait.
    let wait = unsafe { WaitForSingleObject(thread, timeout_ms) };
    if wait == WAIT_OBJECT_0 {
        let mut exit_code = 0u32;
        // SAFETY: thread is signalled and exit_code is a writable local.
        if unsafe { GetExitCodeThread(thread, &mut exit_code) } == 0 {
            return WaitOutcome::Failed(last_error());
        }
        return WaitOutcome::Exited(exit_code);
    }
    if wait == WAIT_TIMEOUT {
        return WaitOutcome::TimedOut;
    }
    WaitOutcome::Failed(last_error())
}

// ---------------------------------------------------------------------------
// Public boundary
// ---------------------------------------------------------------------------

pub(super) fn attach(
    game_pid: u32,
    game_created: u64,
    game_exe: &Path,
    dll_path: &Path,
    pipe_name: &str,
    timeout_ms: u32,
) -> Result<AttachOutcome, Error> {
    // Validate local arguments before opening files or touching the target.
    validate_timeout(timeout_ms)?;
    let _ = encode_pipe_name(pipe_name)?;
    if game_pid == 0 {
        return Err(invalid_argument("目标进程 PID 无效"));
    }
    if game_pid == current_process_id() {
        return Err(invalid_argument("不能向当前进程注入原生库"));
    }
    if !game_exe.is_absolute() {
        return Err(invalid_argument("游戏可执行文件路径必须是绝对路径"));
    }
    if !dll_path.is_absolute() {
        return Err(invalid_argument("原生库路径必须是绝对路径"));
    }
    let dll_wide = encode_path_wide(dll_path)?;
    let dll_bytes = dll_wide
        .len()
        .checked_mul(2)
        .ok_or_else(|| invalid_argument("原生库路径过长"))?;
    let layout = remote_layout(dll_bytes)?;

    // Local-only preparation: a malformed DLL never touches the target.
    let image = fs::read(dll_path).map_err(|error| {
        Error::new(
            "native_dll_unreadable",
            format!("无法读取原生库 {}：{error}", dll_path.display()),
        )
    })?;
    let export_rva = parse_export_rva(&image, EXPORT_NAME).map_err(pe_error)?;
    let loader = load_library_w_address()?;
    let host_pid = current_process_id();
    let host_created = current_process_creation_time()?;
    let params = build_attach_v1(host_pid, host_created, timeout_ms, pipe_name)?;
    let params_bytes = encode_attach_v1(&params);
    let dll_bytes_wide = wide_bytes(&dll_wide);

    // Open once and verify identity on the exact handle used for every write.
    // SAFETY: OpenProcess only returns a handle or null.
    let raw_process = unsafe { OpenProcess(INJECT_ACCESS, 0, game_pid) };
    if raw_process.is_null() {
        return Err(win_error(
            "open_process_failed",
            format!("无法打开游戏进程（PID {game_pid}）"),
            last_error(),
        ));
    }
    // SAFETY: OpenProcess returned a new owned process handle.
    let process = unsafe { OwnedHandle::from_raw_handle(raw_process) };
    let process_handle = process.as_raw_handle();
    verify_target(process_handle, game_pid, game_created, game_exe)?;

    // Declared after `process` so the block always frees before the handle closes.
    let block = RemoteBlock::allocate(process_handle, &layout)?;
    block.write(layout.attach_off, &params_bytes)?;
    block.write(layout.dll_off, &dll_bytes_wide)?;

    // 1) Load neo_game_native.dll by absolute path in a fresh remote thread.
    let loader_thread =
        create_remote_thread(process_handle, loader, block.ptr(layout.dll_off))?;
    let load_wait = load_wait_ms(timeout_ms);
    match wait_thread(loader_thread.as_raw_handle(), load_wait) {
        WaitOutcome::Exited(_) => {
            // The loader exit code cannot carry a 64-bit HMODULE; the module
            // base is resolved below from the target's module list instead.
            drop(loader_thread);
        }
        WaitOutcome::TimedOut => {
            block.defuse();
            return Err(Error::new(
                "load_library_timeout",
                format!("等待原生库加载超时（{load_wait} 毫秒）"),
            ));
        }
        WaitOutcome::Failed(os_error) => {
            block.defuse();
            return Err(win_error(
                "remote_thread_failed",
                "等待原生库加载失败",
                os_error,
            ));
        }
    }

    // Exact normalized path match: a different file with the same basename in
    // the target is never accepted.
    let module_base = match find_module_base(game_pid, dll_path)? {
        Some(base) => base,
        None => {
            return Err(Error::new(
                "load_library_failed",
                format!("目标进程未能加载原生库 {}", dll_path.display()),
            ));
        }
    };
    let attach_address = module_base
        .checked_add(export_rva as usize)
        .ok_or_else(|| Error::new("native_dll_invalid", "原生连接入口地址无效"))?;

    // 2) Call NeoGame_AttachV1(params) outside loader lock; return its V1 status.
    let attach_thread =
        create_remote_thread(process_handle, attach_address, block.ptr(layout.attach_off))?;
    let attach_wait = attach_wait_ms(timeout_ms);
    match wait_thread(attach_thread.as_raw_handle(), attach_wait) {
        WaitOutcome::Exited(status) => {
            drop(attach_thread);
            // The DLL copied the record immediately; the thread has exited, so
            // dropping `block` here safely releases the parameter memory. The
            // loaded native module is never unloaded or freed.
            Ok(AttachOutcome(status))
        }
        WaitOutcome::TimedOut => {
            block.defuse();
            Err(Error::new(
                "attach_call_timeout",
                format!("等待原生连接调用超时（{attach_wait} 毫秒）"),
            ))
        }
        WaitOutcome::Failed(os_error) => {
            block.defuse();
            Err(win_error(
                "remote_thread_failed",
                "等待原生连接调用失败",
                os_error,
            ))
        }
    }
}

pub(super) fn signal_stop(pipe_name: &str) -> Result<(), Error> {
    let event_name = stop_event_name(pipe_name)?;
    let wide: Vec<u16> = event_name.encode_utf16().chain(std::iter::once(0)).collect();
    // Open only: never CreateEvent here. The DLL owns the event and may not
    // have created it yet when this races attach.
    // SAFETY: wide is a NUL-terminated UTF-16 local string.
    let raw = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide.as_ptr()) };
    if raw.is_null() {
        return Err(stop_open_error(last_error()));
    }
    // SAFETY: OpenEventW returned a new owned handle.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: event is a valid event handle with EVENT_MODIFY_STATE rights.
    let ok = unsafe { SetEvent(event.as_raw_handle()) };
    if ok == 0 {
        return Err(win_error(
            "stop_event_signal_failed",
            "无法置位停止事件",
            last_error(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::CreateEventW,
    };

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn unique_pipe(tag: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!(
            r"\\.\pipe\lcta-neo-game-enhancement-{}-{}-{}",
            std::process::id(),
            nanos,
            tag
        )
    }

    #[test]
    fn attach_v1_layout_matches_native_contract() {
        assert_eq!(std::mem::size_of::<AttachV1>(), 408);
        assert_eq!(std::mem::offset_of!(AttachV1, size), 0);
        assert_eq!(std::mem::offset_of!(AttachV1, version), 4);
        assert_eq!(std::mem::offset_of!(AttachV1, reserved), 6);
        assert_eq!(std::mem::offset_of!(AttachV1, host_pid), 8);
        assert_eq!(std::mem::offset_of!(AttachV1, timeout_ms), 12);
        assert_eq!(std::mem::offset_of!(AttachV1, host_created), 16);
        assert_eq!(std::mem::offset_of!(AttachV1, pipe_name), 24);

        let pipe = r"\\.\pipe\lcta-neo-game-enhancement-123";
        let params = build_attach_v1(4242, 0x0102_0304_0506_0708, 10_000, pipe)
            .expect("valid V1 parameters");
        assert_eq!(params.size, 408);
        assert_eq!(params.version, PROTOCOL_VERSION);
        assert_eq!(params.version, 1);
        assert_eq!(params.reserved, 0);
        assert_eq!(params.host_pid, 4242);
        assert_eq!(params.timeout_ms, 10_000);
        assert_eq!(params.host_created, 0x0102_0304_0506_0708);

        let units: Vec<u16> = pipe.encode_utf16().collect();
        assert_eq!(&params.pipe_name[..units.len()], units.as_slice());
        assert!(params.pipe_name[units.len()..]
            .iter()
            .all(|unit| *unit == 0));

        let bytes = encode_attach_v1(&params);
        assert_eq!(bytes.len(), 408);
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 408);
        assert_eq!(u16::from_le_bytes(bytes[4..6].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(bytes[6..8].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 4242);
        assert_eq!(
            u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
            10_000
        );
        assert_eq!(
            u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
            0x0102_0304_0506_0708
        );
        for (index, unit) in units.iter().enumerate() {
            let start = 24 + index * 2;
            assert_eq!(
                u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap()),
                *unit
            );
        }
        let terminator = 24 + units.len() * 2;
        assert_eq!(bytes[terminator], 0);
        assert!(bytes[terminator..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn attach_v1_rejects_bad_timeout_and_pipe() {
        let pipe = r"\\.\pipe\lcta-neo-game-enhancement-123";
        for good in [1u32, 120_000] {
            assert!(build_attach_v1(1, 2, good, pipe).is_ok());
        }
        for bad in [0u32, 120_001, u32::MAX] {
            let error = build_attach_v1(1, 2, bad, pipe)
                .err()
                .expect("invalid timeout must be rejected");
            assert_eq!(error.code, "invalid_arguments");
            assert_eq!(error.status, Some(1));
        }

        let prefix = r"\\.\pipe\";
        let max_fill = 191 - prefix.encode_utf16().count();
        let max_name = format!("{prefix}{}", "a".repeat(max_fill));
        assert_eq!(max_name.encode_utf16().count(), 191);
        let params = build_attach_v1(1, 2, 1, &max_name).expect("191 units fit with NUL");
        assert_eq!(params.pipe_name[190], u16::from(b'a'));
        assert_eq!(params.pipe_name[191], 0);

        let too_long = format!("{prefix}{}", "a".repeat(max_fill + 1));
        assert_eq!(too_long.encode_utf16().count(), 192);
        let error = build_attach_v1(1, 2, 1, &too_long)
            .err()
            .expect("192 units exceed the field");
        assert_eq!(error.code, "invalid_arguments");
        assert_eq!(error.status, Some(1));

        for bad_pipe in [
            "not-a-pipe",
            r"\\.\pipe\",
            "\\\\.\\pipe\\bad\0name",
            "",
        ] {
            let error = build_attach_v1(1, 2, 1, bad_pipe)
                .err()
                .expect("invalid pipe must be rejected");
            assert_eq!(error.code, "invalid_arguments");
            assert_eq!(error.status, Some(1));
        }
    }

    #[test]
    fn attach_rejects_invalid_arguments_before_opening_target() {
        let pipe = r"\\.\pipe\lcta-neo-game-enhancement-123";
        let exe = Path::new(r"C:\Game\LimbusCompany.exe");
        let dll = Path::new(r"C:\Game\neo_game_native.dll");
        let bad_nul_pipe = "\\\\.\\pipe\\valid\0name";
        let cases = [
            attach(0, 1, exe, dll, pipe, 1_000),
            attach(current_process_id(), 1, exe, dll, pipe, 1_000),
            attach(123, 1, exe, dll, pipe, 0),
            attach(123, 1, exe, dll, pipe, 120_001),
            attach(123, 1, exe, dll, r"\\.\pipe\", 1_000),
            attach(123, 1, exe, dll, bad_nul_pipe, 1_000),
            attach(123, 1, exe, dll, "bad-pipe", 1_000),
            attach(123, 1, exe, Path::new(r"neo_game_native.dll"), pipe, 1_000),
            attach(123, 1, Path::new(r"LimbusCompany.exe"), dll, pipe, 1_000),
        ];
        for result in cases {
            let error = result
                .err()
                .expect("invalid arguments must fail before opening the process");
            assert_eq!(error.code, "invalid_arguments");
            assert_eq!(error.status, Some(1));
        }
    }

    #[test]
    fn stop_event_name_strips_pipe_prefix_and_keeps_suffix() {
        assert_eq!(
            stop_event_name(r"\\.\pipe\lcta-neo-game-enhancement-123")
                .expect("valid pipe"),
            r"Local\lcta-neo-game-enhancement-123-stop"
        );
        assert_eq!(
            stop_event_name(r"\\.\pipe\lcta-neo-game-enhancement-123-abc-9")
                .expect("valid pipe with suffix"),
            r"Local\lcta-neo-game-enhancement-123-abc-9-stop"
        );
        for bad in [r"C:\pipe\x", r"\\.\pipe\", "\\\\.\\pipe\\bad\0name", ""] {
            let error = stop_event_name(bad)
                .err()
                .expect("invalid pipe must fail");
            assert_eq!(error.code, "invalid_arguments");
            assert_eq!(error.status, Some(1));
        }
        let error = signal_stop("not-a-pipe").expect_err("invalid pipe must fail");
        assert_eq!(error.code, "invalid_arguments");
    }

    #[test]
    fn stop_open_error_maps_missing_and_os_failures() {
        assert_eq!(
            stop_open_error(ERROR_FILE_NOT_FOUND).code,
            "stop_event_missing"
        );
        let other = stop_open_error(5);
        assert_eq!(other.code, "stop_event_open_failed");
        assert!(other.status.is_none());
    }

    #[test]
    fn signal_stop_reports_missing_event_without_creating_it() {
        let pipe = format!("{}-missing", unique_pipe("signal"));
        let error = signal_stop(&pipe).expect_err("event does not exist");
        assert_eq!(error.code, "stop_event_missing");

        // The failed call must not have created the event.
        let event_name = stop_event_name(&pipe).unwrap();
        let wide: Vec<u16> = event_name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: wide is NUL-terminated; no creation is requested.
        let raw = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide.as_ptr()) };
        if !raw.is_null() {
            // Close before failing so a failed assertion does not leak a handle.
            drop(unsafe { OwnedHandle::from_raw_handle(raw) });
        }
        assert!(raw.is_null(), "signal_stop must never create the stop event");
        assert_eq!(last_error(), ERROR_FILE_NOT_FOUND);
    }

    #[test]
    fn signal_stop_sets_existing_event_and_is_idempotent() {
        let pipe = unique_pipe("signal-existing");
        let event_name = stop_event_name(&pipe).unwrap();
        let wide: Vec<u16> = event_name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: wide is NUL-terminated; manual-reset, initially unsignalled.
        let raw = unsafe { CreateEventW(ptr::null(), 1, 0, wide.as_ptr()) };
        assert!(!raw.is_null(), "CreateEventW failed: {}", last_error());
        // SAFETY: CreateEventW returned a new owned handle.
        let event = unsafe { OwnedHandle::from_raw_handle(raw) };
        // SAFETY: event is a live event handle.
        assert_eq!(
            unsafe { WaitForSingleObject(event.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );

        signal_stop(&pipe).expect("first signal");
        signal_stop(&pipe).expect("repeated signal is idempotent");
        // SAFETY: event is a live event handle.
        assert_eq!(
            unsafe { WaitForSingleObject(event.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );

        drop(event);
        let error = signal_stop(&pipe).expect_err("event was closed");
        assert_eq!(error.code, "stop_event_missing");
    }

    fn synthetic_pe64(function_rva: u32, section_characteristics: u32) -> Vec<u8> {
        const PE_OFFSET: usize = 0x40;
        const COFF_OFFSET: usize = PE_OFFSET + 4;
        const OPTIONAL_OFFSET: usize = COFF_OFFSET + 20;
        const OPTIONAL_SIZE: usize = 240;
        const SECTION_OFFSET: usize = OPTIONAL_OFFSET + OPTIONAL_SIZE;
        const RAW_POINTER: usize = 0x200;
        const RAW_SIZE: usize = 0x1000;
        const SECTION_RVA: u32 = 0x1000;
        const EXPORT_RVA: u32 = 0x1100;
        const EXPORT_SIZE: u32 = 0x100;
        const FUNCTIONS_RVA: u32 = 0x1140;
        const NAMES_RVA: u32 = 0x1148;
        const ORDINALS_RVA: u32 = 0x114c;
        const NAME_RVA: u32 = 0x1160;

        let file_offset = |rva: u32| RAW_POINTER + (rva - SECTION_RVA) as usize;
        let mut image = vec![0u8; RAW_POINTER + RAW_SIZE];
        image[0..2].copy_from_slice(b"MZ");
        put_u32(&mut image, 0x3c, PE_OFFSET as u32);
        image[PE_OFFSET..PE_OFFSET + 4].copy_from_slice(b"PE\0\0");
        put_u16(&mut image, COFF_OFFSET, PE_MACHINE_AMD64);
        put_u16(&mut image, COFF_OFFSET + 2, 1);
        put_u16(&mut image, COFF_OFFSET + 16, OPTIONAL_SIZE as u16);
        put_u16(&mut image, OPTIONAL_OFFSET, PE_MAGIC_PE32_PLUS);
        put_u32(&mut image, OPTIONAL_OFFSET + 56, 0x3000);
        put_u32(&mut image, OPTIONAL_OFFSET + 60, RAW_POINTER as u32);
        put_u32(&mut image, OPTIONAL_OFFSET + 108, 16);
        put_u32(
            &mut image,
            OPTIONAL_OFFSET + EXPORT_DIRECTORY_ENTRY,
            EXPORT_RVA,
        );
        put_u32(
            &mut image,
            OPTIONAL_OFFSET + EXPORT_DIRECTORY_ENTRY + 4,
            EXPORT_SIZE,
        );

        image[SECTION_OFFSET..SECTION_OFFSET + 5].copy_from_slice(b".text");
        put_u32(&mut image, SECTION_OFFSET + 8, RAW_SIZE as u32);
        put_u32(&mut image, SECTION_OFFSET + 12, SECTION_RVA);
        put_u32(&mut image, SECTION_OFFSET + 16, RAW_SIZE as u32);
        put_u32(&mut image, SECTION_OFFSET + 20, RAW_POINTER as u32);
        put_u32(
            &mut image,
            SECTION_OFFSET + 36,
            section_characteristics,
        );

        let export = file_offset(EXPORT_RVA);
        put_u32(&mut image, export + 20, 1);
        put_u32(&mut image, export + 24, 1);
        put_u32(&mut image, export + 28, FUNCTIONS_RVA);
        put_u32(&mut image, export + 32, NAMES_RVA);
        put_u32(&mut image, export + 36, ORDINALS_RVA);
        put_u32(&mut image, file_offset(FUNCTIONS_RVA), function_rva);
        put_u32(&mut image, file_offset(NAMES_RVA), NAME_RVA);
        put_u16(&mut image, file_offset(ORDINALS_RVA), 0);
        let name_offset = file_offset(NAME_RVA);
        image[name_offset..name_offset + 17].copy_from_slice(b"NeoGame_AttachV1\0");
        image
    }

    #[test]
    fn pe_export_rva_parses_attach_v1_export() {
        let image = synthetic_pe64(0x1000, 0x6000_0020);
        assert_eq!(
            parse_export_rva(&image, "NeoGame_AttachV1"),
            Ok(0x1000)
        );
        assert_eq!(
            parse_export_rva(&image, "OtherExport"),
            Err(PeError::MissingExport)
        );

        let forwarded = synthetic_pe64(0x1104, 0x6000_0020);
        assert_eq!(
            parse_export_rva(&forwarded, "NeoGame_AttachV1"),
            Err(PeError::Forwarded)
        );

        let non_executable = synthetic_pe64(0x1000, 0x4000_0040);
        assert_eq!(
            parse_export_rva(&non_executable, "NeoGame_AttachV1"),
            Err(PeError::NotExecutable)
        );
    }

    #[test]
    fn pe_export_rva_rejects_malformed_images_without_panicking() {
        assert_eq!(
            parse_export_rva(&[], "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );
        assert_eq!(
            parse_export_rva(b"MZ", "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );

        let valid = synthetic_pe64(0x1000, 0x6000_0020);
        for cut in [
            0usize, 0x3f, 0x40, 0x43, 0x44, 0x60, 0x150, 0x200, 0x340, 0x343, 0x348, 0x34c,
            0x360, 0x36f,
        ] {
            assert_eq!(
                parse_export_rva(&valid[..cut], "NeoGame_AttachV1"),
                Err(PeError::Malformed),
                "truncated to {cut:#x}"
            );
        }

        let mut bad_machine = valid.clone();
        put_u16(&mut bad_machine, 0x44, 0x14c);
        assert_eq!(
            parse_export_rva(&bad_machine, "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );

        let mut bad_magic = valid.clone();
        put_u16(&mut bad_magic, 0x58, 0x10b);
        assert_eq!(
            parse_export_rva(&bad_magic, "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );

        let mut bad_e_lfanew = valid.clone();
        put_u32(&mut bad_e_lfanew, 0x3c, 0xffff_fff0);
        assert_eq!(
            parse_export_rva(&bad_e_lfanew, "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );

        let mut bad_name_rva = valid.clone();
        put_u32(&mut bad_name_rva, 0x348, 0xffff_0000);
        assert_eq!(
            parse_export_rva(&bad_name_rva, "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );

        let mut bad_ordinal = valid.clone();
        put_u16(&mut bad_ordinal, 0x34c, 1);
        assert_eq!(
            parse_export_rva(&bad_ordinal, "NeoGame_AttachV1"),
            Err(PeError::Malformed)
        );
    }

    #[test]
    fn pe_errors_map_to_stable_codes() {
        assert_eq!(pe_error(PeError::Malformed).code, "native_dll_invalid");
        for error in [PeError::MissingExport, PeError::Forwarded, PeError::NotExecutable] {
            let mapped = pe_error(error);
            assert_eq!(mapped.code, "native_dll_export_missing");
            assert!(mapped.status.is_none());
        }
    }

    #[test]
    fn remote_layout_and_wait_bounds_are_finite() {
        let layout = remote_layout(42).expect("small block");
        assert_eq!(layout.attach_off, 0);
        assert_eq!(layout.dll_off, 408);
        assert_eq!(layout.dll_off % 8, 0);
        assert_eq!(layout.total, 408 + 42);
        assert!(layout.attach_off + std::mem::size_of::<AttachV1>() <= layout.dll_off);
        assert!(remote_layout(0).is_err());
        assert!(remote_layout(usize::MAX).is_err());

        assert_eq!(load_wait_ms(1), LOAD_WAIT_MIN_MS);
        assert_eq!(load_wait_ms(10_000), LOAD_WAIT_MAX_MS);
        assert_eq!(load_wait_ms(120_000), LOAD_WAIT_MAX_MS);
        assert_eq!(attach_wait_ms(1), 1 + ATTACH_WAIT_GRACE_MS);
        assert_eq!(attach_wait_ms(10_000), 10_000 + ATTACH_WAIT_GRACE_MS);
        assert_eq!(attach_wait_ms(120_000), 120_000 + ATTACH_WAIT_GRACE_MS);
        assert_eq!(align8(408), 408);
        assert_eq!(align8(1), 8);
        assert_eq!(align8(9), 16);
    }

    #[test]
    fn path_normalization_is_case_insensitive_and_strips_verbatim() {
        assert_eq!(
            normalize_path(Path::new(r"\\?\C:\Game\LimbusCompany.exe")),
            r"c:\game\limbuscompany.exe"
        );
        assert_eq!(normalize_path(Path::new(r"C:/Game/")), r"c:\game");
        assert_eq!(
            normalize_path(Path::new(r"\\?\UNC\Server\Share\Game.exe")),
            r"\\server\share\game.exe"
        );
        assert!(same_path(
            Path::new(r"C:\Game\LimbusCompany.exe"),
            Path::new(r"c:/game/limbuscompany.exe")
        ));
        assert!(!same_path(
            Path::new(r"C:\Game\LimbusCompany.exe"),
            Path::new(r"C:\Other\LimbusCompany.exe")
        ));
        assert!(!same_path(
            Path::new(r"C:\Game\LimbusCompany.exe"),
            Path::new(r"C:\Game\Other.exe")
        ));

        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let file = dir.path().join("neo_game_native.dll");
        std::fs::write(&file, b"x").unwrap();
        let alias = sub.join("..").join("neo_game_native.dll");
        assert!(same_path(&alias, &file));
    }
}
