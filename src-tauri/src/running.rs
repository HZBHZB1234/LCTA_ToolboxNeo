//! One process snapshot, with separate checks for the game and its launcher.
use anyhow::{ensure, Result};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows_sys::Win32::{Foundation::*, System::Diagnostics::ToolHelp::*};

#[derive(Default)]
pub struct Running {
    pub game: bool,
    pub launcher: bool,
    pub steam: bool,
}

impl Running {
    fn observe(&mut self, name: &str) {
        self.game |= name.eq_ignore_ascii_case("LimbusCompany.exe");
        self.launcher |= name.eq_ignore_ascii_case("LimbusCompany_B.exe");
        self.steam |= name.eq_ignore_ascii_case("steam.exe");
    }
}

pub fn snapshot() -> Result<Running> {
    // SAFETY: the snapshot is closed by OwnedHandle; szExeFile is read only
    // through its first terminator and no process handles are opened.
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(raw != INVALID_HANDLE_VALUE, "无法获取进程列表");
        let _snap = OwnedHandle::from_raw_handle(raw);
        let mut info = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        ensure!(Process32FirstW(raw, &mut info) != 0, "无法检查游戏进程");
        let mut running = Running::default();
        loop {
            let len = info
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(info.szExeFile.len());
            let name = String::from_utf16_lossy(&info.szExeFile[..len]);
            running.observe(&name);
            if Process32NextW(raw, &mut info) == 0 {
                ensure!(GetLastError() == ERROR_NO_MORE_FILES, "进程检查未完成");
                break;
            }
        }
        Ok(running)
    }
}

#[test]
fn distinguishes_game_from_launcher() {
    let mut running = Running::default();
    running.observe("LimbusCompany_B.exe");
    running.observe("Steam.EXE");
    running.observe("NotLimbusCompany.exe");
    assert!(running.launcher && running.steam && !running.game);
    running.observe("limbuscompany.EXE");
    assert!(running.game);
}
