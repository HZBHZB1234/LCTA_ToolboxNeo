use super::Error;
use neo_portable_lethe::Readiness;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs, io,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    time::SystemTime,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{Diagnostics::ToolHelp::*, Threading::*},
};

const GAME: &str = "LimbusCompany.exe";
const DLL: &str = "neo_game_native.dll";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Game {
    pub pid: u32,
    pub created: u64,
    pub exe: PathBuf,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Environment {
    pub game_dir: String,
    pub game_valid: bool,
    pub game_pid: Option<u32>,
    #[serde(skip)]
    pub readiness: Option<Result<Readiness, Error>>,
    pub game_assembly_sha256: Option<String>,
    loaders: Vec<Loader>,
    native_available: bool,
    native_embedded: bool,
    pub native_path: Option<PathBuf>,
    pub errors: Vec<Error>,
}

#[derive(Clone, Serialize)]
struct Loader {
    name: &'static str,
    exists: bool,
    // Null means there is no matching game or module enumeration failed.
    loaded: Option<bool>,
}

#[derive(Clone, Default)]
pub(super) struct Probe {
    pub exe: Option<PathBuf>,
    pub game: Option<Game>,
    requires_lethe: bool,
    hash: Option<(PathBuf, SystemTime, u64, String)>,
}

pub(super) fn installation(dir: &str) -> Option<PathBuf> {
    let dir = Path::new(dir);
    if !dir.is_absolute() {
        return None;
    }
    let dir = dir.canonicalize().ok()?;
    let exe = dir.join(GAME).canonicalize().ok()?;
    (exe.is_file() && exe.parent() == Some(&dir) && exe.file_name()?.eq_ignore_ascii_case(GAME))
        .then_some(exe)
}

fn digest(file: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(file)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(embedded_game_native)]
fn native_path(database: &Path) -> Option<PathBuf> {
    Some(
        database
            .join("native")
            .join(env!("NEO_GAME_NATIVE_SHA256"))
            .join(DLL),
    )
}

#[cfg(not(embedded_game_native))]
fn native_path(_database: &Path) -> Option<PathBuf> {
    // Prefer a sidecar. A development build may use the sibling release/debug output.
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
    [
        dir.to_owned(),
        dir.join("../release"),
        dir.join("../debug"),
        target.join("release"),
        target.join("debug"),
    ]
    .into_iter()
    .map(|d| d.join(DLL))
    .find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
    .and_then(|p| p.canonicalize().ok())
}

#[cfg(any(embedded_game_native, test))]
fn materialize(path: &Path, packed: &[u8], len: usize, expected: &str) -> Result<(), Error> {
    let valid = || {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.len() == len as u64)
            && digest(path).is_ok_and(|hash| hash == expected)
    };
    if valid() {
        return Ok(());
    }
    let invalid = || Error::new("native_invalid", "内嵌原生库校验失败");
    let bytes = zstd::bulk::decompress(packed, len).map_err(|_| invalid())?;
    if bytes.len() != len || format!("{:x}", Sha256::digest(&bytes)) != expected {
        return Err(invalid());
    }
    crate::storage::write(path, &bytes).map_err(Error::storage)?;
    if !valid() {
        return Err(invalid());
    }
    Ok(())
}

// Only materialize embedded bytes after consent, never in the game installation.
#[cfg(embedded_game_native)]
pub(super) fn prepare_dll(path: &Path) -> Result<(), Error> {
    static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/neo_game_native.dll.zst"));
    materialize(
        path,
        PACKED,
        env!("NEO_GAME_NATIVE_SIZE")
            .parse()
            .expect("build-time DLL size"),
        env!("NEO_GAME_NATIVE_SHA256"),
    )
}

#[cfg(not(embedded_game_native))]
pub(super) fn prepare_dll(_path: &Path) -> Result<(), Error> {
    Ok(())
}

impl Probe {
    // A config edit or a disappearing event must not release a pending game.
    // Forget the requirement only when the game instance changes.
    fn readiness(&mut self, game: Option<Game>) -> Option<Result<Readiness, Error>> {
        if self.game != game {
            self.requires_lethe = false;
            self.game = game;
        }
        let game = self.game.as_ref()?;
        let dir = game.exe.parent()?;
        let state = neo_portable_lethe::probe(dir, game.pid, game.created);
        Some(match state {
            Ok(Readiness::Independent) if self.requires_lethe => Ok(Readiness::Missing),
            Ok(Readiness::Independent) => Ok(Readiness::Independent),
            Ok(state) => {
                self.requires_lethe = true;
                Ok(state)
            }
            Err(e) => {
                let code = match e.kind() {
                    io::ErrorKind::Unsupported => "lethe_protocol",
                    io::ErrorKind::InvalidData => "lethe_installation",
                    _ => "lethe_check",
                };
                Err(Error::new(
                    code,
                    format!("无法确认 PortableLethe 状态：{e}"),
                ))
            }
        })
    }

    pub fn scan(&mut self, root: &Path, database: &Path, force: bool) -> Environment {
        let mut errors = vec![];
        let game_dir = crate::storage::config(root)
            .map(|c| c.game)
            .unwrap_or_else(|e| {
                errors.push(Error::new("config", format!("无法读取游戏目录：{e}")));
                String::new()
            });
        let dir = Path::new(&game_dir);
        self.exe = installation(&game_dir);
        let game = self.exe.as_deref().and_then(|exe| {
            find_game(exe).unwrap_or_else(|e| {
                errors.push(Error::new(
                    "process_check",
                    format!("无法确认游戏进程：{e}"),
                ));
                None
            })
        });
        let readiness = self.readiness(game);
        let modules = self.game.as_ref().and_then(|game| {
            modules(game.pid)
                .map_err(|e| {
                    errors.push(Error::new(
                        "module_check",
                        format!("无法读取已加载模块：{e}"),
                    ));
                })
                .ok()
        });
        let loaders = [
            (
                "BepInEx",
                &[
                    "BepInEx",
                    "BepInEx/core/BepInEx.dll",
                    "BepInEx/core/BepInEx.Core.dll",
                ][..],
            ),
            (
                "PortableLethe",
                &[
                    neo_portable_lethe::SHIM,
                    "BepInEx/plugins/PortableLethe.Redirect.dll",
                    "PortableLethe/host/PortableLethe.Host.dll",
                    "PortableLethe.dll",
                    "BepInEx/plugins/PortableLethe.dll",
                    "BepInEx/plugins/PortableLethe/PortableLethe.dll",
                ],
            ),
            (
                "CommonLib",
                &[
                    "CommonLib.dll",
                    "BepInEx/plugins/CommonLib.dll",
                    "BepInEx/plugins/CommonLib/CommonLib.dll",
                ],
            ),
            ("winhttp.dll", &["winhttp.dll"]),
            ("doorstop_config.ini", &["doorstop_config.ini"]),
        ]
        .into_iter()
        .map(|(name, files)| Loader {
            name,
            exists: dir.is_absolute() && files.iter().any(|p| dir.join(p).exists()),
            loaded: modules.as_ref().and_then(|list| {
                if name.ends_with(".ini") {
                    return None;
                }
                Some(files.iter().any(|p| {
                    list.iter()
                        .any(|m| m.eq_ignore_ascii_case(p.rsplit('/').next().unwrap()))
                }))
            }),
        })
        .collect();
        let game_assembly_sha256 = dir
            .is_absolute()
            .then(|| {
                self.assembly(&dir.join("GameAssembly.dll"), force)
                    .map_err(|e| {
                        errors.push(Error::new(
                            "assembly_read",
                            format!("无法读取 GameAssembly.dll：{e}"),
                        ));
                    })
                    .ok()
            })
            .flatten();
        let native_path = native_path(database);
        Environment {
            game_dir,
            game_valid: self.exe.is_some(),
            game_pid: self.game.as_ref().map(|g| g.pid),
            readiness,
            game_assembly_sha256,
            loaders,
            native_available: native_path.is_some(),
            native_embedded: cfg!(embedded_game_native),
            native_path,
            errors,
        }
    }

    fn assembly(&mut self, path: &Path, force: bool) -> io::Result<String> {
        let meta = path.metadata()?;
        let modified = meta.modified()?;
        if !force {
            if let Some((p, t, len, hash)) = &self.hash {
                if p == path && *t == modified && *len == meta.len() {
                    return Ok(hash.clone());
                }
            }
        }
        let hash = digest(path)?;
        self.hash = Some((path.to_owned(), modified, meta.len(), hash.clone()));
        Ok(hash)
    }
}

fn snapshot(flags: u32, pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: Toolhelp returns a new owned snapshot handle or INVALID_HANDLE_VALUE.
    unsafe {
        let handle = CreateToolhelp32Snapshot(flags, pid);
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

#[cfg(test)]
#[test]
fn native_archive_is_bounded_verified_and_reused() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("native").join(DLL);
    let raw = b"native test fixture";
    let hash = format!("{:x}", Sha256::digest(raw));
    let packed = zstd::bulk::compress(raw, 1).unwrap();
    for (payload, len, expected) in [
        (&packed[..], raw.len() - 1, hash.as_str()),
        (&packed, raw.len() + 1, &hash),
        (&packed, raw.len(), "wrong"),
        (&packed[0..4], raw.len(), &hash),
    ] {
        assert_eq!(
            materialize(&file, payload, len, expected).unwrap_err().code,
            "native_invalid"
        );
        assert!(!file.exists());
    }
    materialize(&file, &packed, raw.len(), &hash).unwrap();
    assert_eq!(fs::read(&file).unwrap(), raw);
    // An intact cache skips decompression. Same-length corruption must not.
    materialize(&file, &[], raw.len(), &hash).unwrap();
    fs::write(&file, vec![0; raw.len()]).unwrap();
    assert!(materialize(&file, &[], raw.len(), &hash).is_err());
    assert_eq!(fs::read(&file).unwrap(), vec![0; raw.len()]);
    materialize(&file, &packed, raw.len(), &hash).unwrap();
    assert_eq!(fs::read(&file).unwrap(), raw);
}

#[cfg(all(test, embedded_game_native))]
#[test]
fn embedded_native_is_lazy_and_uses_the_original_digest() {
    let database = tempfile::tempdir().unwrap();
    let file = native_path(database.path()).unwrap();
    assert!(!file.exists());
    prepare_dll(&file).unwrap();
    let hash = digest(&file).unwrap();
    assert_eq!(file, database.path().join("native").join(hash).join(DLL));
}

#[cfg(test)]
#[test]
fn portable_lethe_wait_survives_config_edits_but_not_a_new_process() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::create_dir_all(path.join("BepInEx/core")).unwrap();
    fs::write(path.join(neo_portable_lethe::SHIM), []).unwrap();
    fs::write(path.join("winhttp.dll"), []).unwrap();
    let ini = path.join("doorstop_config.ini");
    fs::write(&ini, "[PortableLethe]\nil2cpp_ready = event-v1").unwrap();
    let mut probe = Probe::default();
    let mut game = Game {
        pid: 1,
        created: 3,
        exe: path.join(GAME),
    };
    let mut check = |game: &Game| probe.readiness(Some(game.clone())).unwrap().unwrap();
    assert_eq!(check(&game), Readiness::Missing);
    fs::write(&ini, "[General]\nenabled=false").unwrap();
    assert_eq!(check(&game), Readiness::Missing);
    game.created += 1;
    assert_eq!(check(&game), Readiness::Independent);
}

fn wide(buffer: &[u16]) -> OsString {
    OsString::from_wide(buffer.split(|&c| c == 0).next().unwrap_or_default())
}

fn find_game(exe: &Path) -> io::Result<Option<Game>> {
    let list = snapshot(TH32CS_SNAPPROCESS, 0)?;
    let mut matches = None;
    // SAFETY: The initialized record has the API size. The snapshot stays open
    // throughout enumeration. Only image names matching GAME are queried.
    unsafe {
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(list.as_raw_handle(), &mut entry);
        while ok != 0 {
            if wide(&entry.szExeFile).eq_ignore_ascii_case(GAME) {
                if let Some(game) = identify(entry.th32ProcessID, exe)? {
                    if matches.is_some() {
                        return Err(io::Error::other("同一目录有多个游戏进程"));
                    }
                    matches = Some(game);
                }
            }
            ok = Process32NextW(list.as_raw_handle(), &mut entry);
        }
    }
    Ok(matches)
}

fn identify(pid: u32, exe: &Path) -> io::Result<Option<Game>> {
    // SAFETY: Only request query and wait rights. All outputs are writable locals,
    // the buffer size is in UTF-16 units and the handle has a single owner.
    unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if PathBuf::from(OsString::from_wide(&path[..len as usize])).canonicalize()? != exe {
            return Ok(None);
        }
        let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        if GetProcessTimes(
            process.as_raw_handle(),
            &mut start,
            &mut exit,
            &mut kernel,
            &mut user,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let created = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
        match WaitForSingleObject(process.as_raw_handle(), 0) {
            WAIT_TIMEOUT => {}
            WAIT_OBJECT_0 => return Ok(None),
            _ => return Err(io::Error::last_os_error()),
        }
        Ok(Some(Game {
            pid,
            created,
            exe: exe.to_owned(),
        }))
    }
}

fn modules(pid: u32) -> io::Result<Vec<String>> {
    let list = snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)?;
    let mut names = vec![];
    // SAFETY: The snapshot remains owned and entry is correctly sized and writable.
    unsafe {
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        if Module32FirstW(list.as_raw_handle(), &mut entry) == 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            names.push(wide(&entry.szModule).to_string_lossy().into_owned());
            if Module32NextW(list.as_raw_handle(), &mut entry) == 0 {
                break;
            }
        }
    }
    Ok(names)
}
