//! Small Windows helpers for the injected host. All memory reads are in the
//! current process and guarded by explicit bounds/protection checks.
#![cfg(windows)]
use neo_game_enhancement::pe::IMAGE_SCN_MEM_EXECUTE;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId};

/// Synthesizes a short key press to the foreground window (M01 story skip).
/// Used only when a real story-scene callback asks for it.
pub fn send_key(vk: u16) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    };
    for up in [false, true] {
        let mut input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        // Keep the full x64 INPUT union size (40 bytes); do not trim.
        unsafe {
            SendInput(1, &mut input, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

pub fn module_handle(name: &str) -> Option<HMODULE> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    (!handle.is_null()).then_some(handle)
}

/// Resolves an export by module and export name and validates that it is an
/// executable, non-forwarded RVA of the loaded image. Returns stable reason
/// codes so callers can surface them as receipts.
pub fn module_export(module: &str, name: &str) -> Result<usize, &'static str> {
    let handle = module_handle(module).ok_or("module_not_loaded")?;
    let cname = std::ffi::CString::new(name).map_err(|_| "invalid_export_name")?;
    let proc = unsafe { GetProcAddress(handle, cname.as_ptr() as *const u8) };
    let addr = proc.map(|f| f as usize).unwrap_or(0);
    if addr == 0 {
        return Err("export_not_found");
    }
    validate_loaded_export(handle, name, addr)?;
    if !is_executable_address(addr) {
        return Err("export_not_executable");
    }
    Ok(addr)
}

pub fn module_path(module: HMODULE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    String::from_utf16(&buf[..len]).ok()
}

pub fn normalize_path(text: &str) -> String {
    text.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

pub fn same_directory(module_file: &str, expected_dir: &str) -> bool {
    let module = normalize_path(module_file);
    let dir = normalize_path(expected_dir);
    match module.rfind('\\') {
        Some(pos) => module[..pos] == dir,
        None => false,
    }
}

/// Reads the PE headers of a loaded image and returns `(base, SizeOfImage)`.
pub fn module_bounds(module: HMODULE) -> Option<(usize, usize)> {
    let base = module as usize;
    if base == 0 {
        return None;
    }
    unsafe {
        let dos = std::slice::from_raw_parts(base as *const u8, 0x40);
        if &dos[0..2] != b"MZ" {
            return None;
        }
        let pe = u32::from_le_bytes(dos[0x3c..0x40].try_into().ok()?) as usize;
        if pe > 0x1000 {
            return None;
        }
        let header = std::slice::from_raw_parts((base + pe) as *const u8, 24 + 64);
        if &header[0..4] != b"PE\0\0" {
            return None;
        }
        let machine = u16::from_le_bytes(header[4..6].try_into().ok()?);
        if machine != 0x8664 {
            return None;
        }
        let opt = 24usize;
        let magic = u16::from_le_bytes(header[opt..opt + 2].try_into().ok()?);
        if magic != 0x20b {
            return None;
        }
        let size = u32::from_le_bytes(header[opt + 56..opt + 60].try_into().ok()?) as usize;
        if size == 0 || size > 1024 * 1024 * 1024 {
            return None;
        }
        Some((base, size))
    }
}

/// Validates that `name` is a non-forwarded export of the loaded module and
/// that `resolved` is the exact RVA-derived address in an executable section.
/// Also rejects export directory entries whose target is outside the image.
pub fn validate_loaded_export(
    module: HMODULE,
    name: &str,
    resolved: usize,
) -> Result<(), &'static str> {
    let (base, size) = module_bounds(module).ok_or("invalid_module_headers")?;
    if resolved < base || resolved >= base.saturating_add(size) {
        return Err("address_outside_image");
    }
    unsafe {
        let pe = u32::from_le_bytes(std::slice::from_raw_parts((base + 0x3c) as *const u8, 4).try_into().unwrap()) as usize;
        if pe > 0x1000 {
            return Err("invalid_pe_header");
        }
        let file_header = (base + pe) as *const u8;
        let sections = u16::from_le_bytes(std::slice::from_raw_parts(file_header.add(6), 2).try_into().unwrap()) as usize;
        let opt_size = u16::from_le_bytes(std::slice::from_raw_parts(file_header.add(20), 2).try_into().unwrap()) as usize;
        let opt = file_header.add(24);
        let num_dirs = u32::from_le_bytes(std::slice::from_raw_parts(opt.add(108), 4).try_into().unwrap());
        if num_dirs < 1 || opt_size < 112 {
            return Err("no_export_directory");
        }
        let dir_rva = u32::from_le_bytes(std::slice::from_raw_parts(opt.add(112), 4).try_into().unwrap()) as usize;
        let dir_size = u32::from_le_bytes(std::slice::from_raw_parts(opt.add(116), 4).try_into().unwrap()) as usize;
        if dir_rva == 0 || dir_size < 40 || dir_rva + 40 > size {
            return Err("invalid_export_directory");
        }
        let dir = (base + dir_rva) as *const u8;
        let num_names = u32::from_le_bytes(std::slice::from_raw_parts(dir.add(24), 4).try_into().unwrap()) as usize;
        let funcs_rva = u32::from_le_bytes(std::slice::from_raw_parts(dir.add(28), 4).try_into().unwrap()) as usize;
        let names_rva = u32::from_le_bytes(std::slice::from_raw_parts(dir.add(32), 4).try_into().unwrap()) as usize;
        let ords_rva = u32::from_le_bytes(std::slice::from_raw_parts(dir.add(36), 4).try_into().unwrap()) as usize;
        if num_names > 100_000 {
            return Err("invalid_export_table");
        }
        let mut found_rva: Option<usize> = None;
        for i in 0..num_names {
            let name_rva = u32::from_le_bytes(
                std::slice::from_raw_parts((base + names_rva + i * 4) as *const u8, 4)
                    .try_into()
                    .unwrap(),
            ) as usize;
            if name_rva >= size {
                return Err("invalid_export_name");
            }
            let ptr = (base + name_rva) as *const u8;
            // Bound the name scan to the image end.
            let max = (base + size - (base + name_rva)).min(512);
            let mut len = 0usize;
            while len < max && *ptr.add(len) != 0 {
                len += 1;
            }
            if len == max {
                return Err("invalid_export_name");
            }
            let bytes = std::slice::from_raw_parts(ptr, len);
            if bytes == name.as_bytes() {
                let ordinal = u16::from_le_bytes(
                    std::slice::from_raw_parts((base + ords_rva + i * 2) as *const u8, 2)
                        .try_into()
                        .unwrap(),
                ) as usize;
                let func_rva = u32::from_le_bytes(
                    std::slice::from_raw_parts((base + funcs_rva + ordinal * 4) as *const u8, 4)
                        .try_into()
                        .unwrap(),
                ) as usize;
                found_rva = Some(func_rva);
                break;
            }
        }
        let rva = found_rva.ok_or("export_not_found")?;
        if rva >= dir_rva && rva < dir_rva.saturating_add(dir_size) {
            return Err("forwarded_export");
        }
        // Find the section containing the function RVA and require execute.
        let section_table = opt.add(opt_size) as *const u8;
        let mut executable = false;
        for i in 0..sections {
            let sec = section_table.add(i * 40);
            let vsize = u32::from_le_bytes(std::slice::from_raw_parts(sec.add(8), 4).try_into().unwrap()) as usize;
            let va = u32::from_le_bytes(std::slice::from_raw_parts(sec.add(12), 4).try_into().unwrap()) as usize;
            let raw = u32::from_le_bytes(std::slice::from_raw_parts(sec.add(16), 4).try_into().unwrap()) as usize;
            let characteristics = u32::from_le_bytes(std::slice::from_raw_parts(sec.add(36), 4).try_into().unwrap());
            let span = vsize.max(raw);
            if rva >= va && rva < va.saturating_add(span) {
                executable = characteristics & IMAGE_SCN_MEM_EXECUTE != 0;
                break;
            }
        }
        if !executable {
            return Err("export_not_executable");
        }
        if base + rva != resolved {
            return Err("address_rva_mismatch");
        }
        Ok(())
    }
}

/// Checks committed and executable protection for an address in this process.
pub fn is_executable_address(addr: usize) -> bool {
    if addr == 0 {
        return false;
    }
    unsafe {
        let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        let written = VirtualQuery(
            addr as *const c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        );
        if written != std::mem::size_of::<MEMORY_BASIC_INFORMATION>() {
            return false;
        }
        if info.State != MEM_COMMIT {
            return false;
        }
        let protect = info.Protect;
        if protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
            return false;
        }
        matches!(
            protect & 0xff,
            PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
        )
    }
}

pub fn flush_instruction_cache(addr: usize, len: usize) {
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), addr as *const c_void, len);
    }
}

pub fn current_thread_id() -> u32 {
    unsafe { GetCurrentThreadId() }
}

pub fn sleep_ms(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// Minimal file-backed wait so unit tests and production use the same helpers.
pub fn current_process() -> HANDLE {
    unsafe { GetCurrentProcess() }
}

pub fn close_handle(handle: HANDLE) {
    if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
        unsafe {
            CloseHandle(handle);
        }
    }
}

pub fn last_error_code() -> u32 {
    unsafe { GetLastError() }
}

pub fn wait_handle(handle: HANDLE, timeout_ms: u32) -> bool {
    unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(handle, timeout_ms) == WAIT_OBJECT_0 }
}
