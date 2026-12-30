//! Read-only consumer of PortableLethe's per-process IL2CPP ready event.
//! The desktop polls this before connecting. The runtime checks again locally.
#![cfg(windows)]

use std::{
    fs, io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::SYNCHRONIZE,
    System::Threading::{GetCurrentProcess, GetProcessTimes, OpenEventW, WaitForSingleObject},
};

pub const SHIM: &str = "BepInEx/core/PortableLethe.Shim.dll";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// No active PortableLethe configuration or event. Use normal startup.
    Independent,
    /// An enabled installation may still be starting or predate event-v1.
    Missing,
    Pending,
    Ready,
}

fn configured(dir: &Path) -> io::Result<bool> {
    let ini = match fs::read_to_string(dir.join("doorstop_config.ini")) {
        Ok(ini) => ini,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let mut section = "";
    let mut enabled = None;
    let mut target = None;
    let mut protocol = None;
    for line in ini.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with([';', '#']) {
            continue;
        }
        // A '#' or ';' inside a game directory is part of the path.
        let line = line.split_once(" ;").map_or(line, |(s, _)| s).trim_end();
        let line = line.split_once(" #").map_or(line, |(s, _)| s).trim_end();
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = header.trim();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches(['"', '\'']);
        if section.eq_ignore_ascii_case("General") {
            if key.eq_ignore_ascii_case("enabled") {
                enabled.get_or_insert(value);
            } else if key.eq_ignore_ascii_case("target_assembly") {
                target.get_or_insert(value);
            }
        } else if section.eq_ignore_ascii_case("PortableLethe")
            && key.eq_ignore_ascii_case("il2cpp_ready")
        {
            protocol.get_or_insert(value);
        }
    }
    if enabled.is_some_and(|v| v.eq_ignore_ascii_case("false") || v == "0") {
        return Ok(false);
    }
    // Windows path components handle slash direction, repeated separators and ".".
    let shim = target.is_some_and(|path| {
        Path::new(&path.to_ascii_lowercase()).ends_with(SHIM.to_ascii_lowercase())
    });
    if !shim && protocol.is_none() {
        return Ok(false);
    }
    if protocol.is_some_and(|p| !p.eq_ignore_ascii_case("event-v1")) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unknown PortableLethe protocol",
        ));
    }
    if !dir.join("winhttp.dll").is_file() || !dir.join(SHIM).is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete PortableLethe installation",
        ));
    }
    Ok(true)
}

fn event_name(pid: u32, created: u64) -> Vec<u16> {
    format!(r"Local\PortableLethe.Ready.v1.{pid}.{created:016x}")
        .encode_utf16()
        .chain([0])
        .collect()
}

/// Poll without retaining a handle, consuming a signal or creating an event.
/// A live event is authoritative even when Doorstop was enabled outside the INI.
pub fn probe(dir: &Path, pid: u32, created: u64) -> io::Result<Readiness> {
    let required = configured(dir)?;
    let name = event_name(pid, created);
    // SAFETY: name is NUL-terminated and stays alive throughout the call.
    let raw = unsafe { OpenEventW(SYNCHRONIZE, 0, name.as_ptr()) };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_FILE_NOT_FOUND as i32) {
            return Err(error);
        }
        return Ok(if required {
            Readiness::Missing
        } else {
            Readiness::Independent
        });
    }
    // SAFETY: OpenEventW returned an owned handle with wait-only access.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    // SAFETY: the owned event stays live until after this nonblocking wait.
    match unsafe { WaitForSingleObject(event.as_raw_handle(), 0) } {
        WAIT_OBJECT_0 => Ok(Readiness::Ready),
        WAIT_TIMEOUT => Ok(Readiness::Pending),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Rebuild the event identity inside the game, independently of the desktop.
pub fn current() -> io::Result<Readiness> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: current process pseudo-handle, four distinct writable FILETIMEs.
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    probe(dir, std::process::id(), ticks)
}

#[cfg(test)]
mod tests;
