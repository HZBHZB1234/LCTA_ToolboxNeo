use super::*;
use tempfile::{tempdir, TempDir};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

fn installation(config: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join("BepInEx/core")).unwrap();
    for file in ["winhttp.dll", SHIM] {
        fs::write(dir.path().join(file), []).unwrap();
    }
    fs::write(dir.path().join("doorstop_config.ini"), config).unwrap();
    dir
}

#[test]
fn recognizes_packaged_and_legacy_configs_in_the_game_dir() {
    for ini in [
        "[General]\nenabled=true\n[PortableLethe]\nil2cpp_ready = event-v1",
        "[GENERAL]\ntarget_assembly = BepInEx\\core\\PortableLethe.Shim.dll",
        "\u{feff}[General]\r\nenabled = TRUE\r\nTarget_Assembly = \"./bepinex/CORE/portablelethe.shim.dll\" ; legacy",
        "[general]\ntarget_assembly = C:/game/BepInEx/core/PortableLethe.Shim.dll",
        "[general]\ntarget_assembly = C:/Games#1/BepInEx//core/PortableLethe.Shim.dll",
    ] {
        let dir = installation(ini);
        assert_eq!(probe(dir.path(), 1, 2).unwrap(), Readiness::Missing);
    }
}

#[test]
fn disabled_unrelated_and_missing_configs_do_not_require_an_event() {
    let empty = tempdir().unwrap();
    assert_eq!(probe(empty.path(), 1, 2).unwrap(), Readiness::Independent);
    for ini in [
        "[General]\nenabled=false\n[PortableLethe]\nil2cpp_ready=event-v1",
        "[General]\ntarget_assembly=BepInEx/core/BepInEx.Preloader.dll",
        "[Other]\nil2cpp_ready=event-v1\ntarget_assembly=BepInEx/core/PortableLethe.Shim.dll",
        "# PortableLethe\n; [PortableLethe]\nil2cpp_ready=event-v1",
    ] {
        let dir = installation(ini);
        assert_eq!(probe(dir.path(), 1, 2).unwrap(), Readiness::Independent);
    }
}

#[test]
fn unknown_protocol_or_missing_files_fail_closed() {
    let dir = installation("[PortableLethe]\nil2cpp_ready=event-v2");
    assert_eq!(
        probe(dir.path(), 1, 2).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    for file in [SHIM, "winhttp.dll"] {
        let dir = installation("[PortableLethe]\nil2cpp_ready=event-v1");
        fs::remove_file(dir.path().join(file)).unwrap();
        assert_eq!(
            probe(dir.path(), 1, 2).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn v1_name_uses_decimal_pid_and_lowercase_padded_filetime() {
    let name = event_name(12345, 0x1abcdeffedcba98);
    assert_eq!(name.last(), Some(&0));
    assert_eq!(
        String::from_utf16(&name[..name.len() - 1]).unwrap(),
        r"Local\PortableLethe.Ready.v1.12345.01abcdeffedcba98"
    );
}

// Only the test producer owns and signals a manual-reset event.
fn producer(pid: u32, created: u64) -> OwnedHandle {
    let name = event_name(pid, created);
    // SAFETY: valid terminated name, no security attributes, manual reset.
    let raw = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
    assert!(!raw.is_null());
    // SAFETY: successful CreateEventW transfers one handle to the caller.
    unsafe { OwnedHandle::from_raw_handle(raw) }
}

#[test]
fn handles_late_creation_late_readers_pid_reuse_and_producer_exit() {
    let dir = installation("[PortableLethe]\nil2cpp_ready=event-v1");
    let bare = tempdir().unwrap();
    let pid = std::process::id();
    let created = 0x00123456_abcdef01;
    let read = || probe(dir.path(), pid, created).unwrap();
    assert_eq!(read(), Readiness::Missing);
    let event = producer(pid, created);
    for _ in 0..3 {
        assert_eq!(read(), Readiness::Pending);
        assert_eq!(
            probe(bare.path(), pid, created).unwrap(),
            Readiness::Pending
        );
    }
    // SAFETY: this test holds the producer handle.
    assert_ne!(unsafe { SetEvent(event.as_raw_handle()) }, 0);
    assert_eq!(
        probe(dir.path(), pid, created + 1).unwrap(),
        Readiness::Missing
    );
    assert_eq!(
        probe(dir.path(), pid + 1, created).unwrap(),
        Readiness::Missing
    );
    assert_eq!(read(), Readiness::Ready);
    assert_eq!(read(), Readiness::Ready);
    assert_eq!(probe(bare.path(), pid, created).unwrap(), Readiness::Ready);
    drop(event);
    assert_eq!(read(), Readiness::Missing);
}

#[test]
fn runtime_reader_observes_only_its_own_process_event() {
    let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: current process and distinct writable locals.
    assert_ne!(
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut start,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        },
        0
    );
    let created = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    let event = producer(std::process::id(), created);
    assert_eq!(current().unwrap(), Readiness::Pending);
    // SAFETY: this test holds the producer handle.
    assert_ne!(unsafe { SetEvent(event.as_raw_handle()) }, 0);
    assert_eq!(current().unwrap(), Readiness::Ready);
    drop(event);
    assert_eq!(current().unwrap(), Readiness::Independent);
}
