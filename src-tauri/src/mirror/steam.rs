//! Only the short-lived --mirror-steam process loads Steamworks. It accepts
//! neither DLL paths nor URLs from IPC. No Steam ticket leaves that process.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use libloading::os::windows::Library;
use sha2::{Digest, Sha512};
use std::process::Command;
use std::{
    ffi::c_void,
    io::{Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Stdio},
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, JobObjects::*},
};

pub fn processes() -> Result<(bool, bool)> {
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
        let (mut game, mut steam) = (false, false);
        loop {
            let len = info
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(info.szExeFile.len());
            let name = String::from_utf16_lossy(&info.szExeFile[..len]);
            game |= name.eq_ignore_ascii_case("LimbusCompany.exe")
                || name.eq_ignore_ascii_case("LimbusCompany_B.exe");
            steam |= name.eq_ignore_ascii_case("steam.exe");
            if Process32NextW(raw, &mut info) == 0 {
                ensure!(GetLastError() == ERROR_NO_MORE_FILES, "进程检查未完成");
                break;
            }
        }
        Ok((game, steam))
    }
}
pub fn dll() -> Result<PathBuf> {
    let game = PathBuf::from(find_game());
    ensure!(game.is_absolute(), "请先用 Steam 安装边狱公司");
    let path = game.join("LimbusCompany_Data/Plugins/x86_64/steam_api64.dll");
    plain(&path).context("未找到 Steam 组件，请验证游戏完整性")?;
    ensure!(
        fs::metadata(&path)?.len() >= 100_000,
        "Steam 组件文件不完整"
    );
    Ok(path)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    game_version: String,
    synchronous_data_version: u64,
    request: u64,
    response: u64,
    xor_source: String,
    base64_source: String,
}

impl Profile {
    fn fetch(api: &mut api::Api) -> Result<Self> {
        let p = api.send("/protocol/profile", None, None)?;
        let p = &p["profile"];
        let l = api.send("/protocol/codec-literals", None, None)?;
        let l = &l["literals"];
        verify_profile(p, l)?;
        let pair = &p["packet_ids"]["auth.sign_in_steam"];
        let profile = Self {
            game_version: required(p, "game_version")?.into(),
            synchronous_data_version: p["synchronous_data_version"]
                .as_u64()
                .filter(|v| *v > 0)
                .context("缺少数据版本")?,
            request: pair["request"].as_u64().context("缺少登录请求编号")?,
            response: pair["response"].as_u64().context("缺少登录响应编号")?,
            xor_source: required(l, "xor_source")?.into(),
            base64_source: required(l, "base64_source")?.into(),
        };
        ensure!(
            profile.game_version.len() <= 64
                && profile.game_version.is_ascii()
                && profile.xor_source.len() <= 256
                && profile.base64_source.len() <= 4096,
            "登录协议格式无效"
        );
        Ok(profile)
    }

    // Wire compatibility with the supplied client GameSessionCodec. Protocol
    // material comes from the versioned service, never from game files.
    fn transform(&self, bytes: &mut [u8], timestamp: u64) -> Result<()> {
        let source = self.xor_source.as_bytes();
        let mut material = STANDARD
            .decode(&self.base64_source)
            .context("登录协议格式错误")?;
        ensure!(
            !material.is_empty() && !source.is_empty(),
            "登录协议数据缺失"
        );
        for (i, b) in material.iter_mut().enumerate() {
            *b = (*b ^ source[i % source.len()])
                .wrapping_add(5)
                .rotate_right(4);
        }
        let key = Sha512::digest(material);
        for (i, b) in bytes.iter_mut().enumerate() {
            *b ^= key[(timestamp.wrapping_sub(3) as usize % 64 + i) % 64];
        }
        Ok(())
    }

    fn exchange(&self, ticket: &[u8]) -> Result<Session> {
        use std::fmt::Write;
        let mut token = Zeroizing::new(String::with_capacity(ticket.len() * 2));
        for byte in ticket {
            write!(token, "{byte:02X}")?;
        }
        let mut bytes = Zeroizing::new(serde_json::to_vec(&json!({
            "userAuth":{"uid":0,"dbid":0,"authCode":"","version":self.game_version,"synchronousDataVersion":self.synchronous_data_version},
            "parameters":{"steamToken":token.as_str(),"version":self.game_version,"deviceModel":"Desktop","deviceLanguage":"ChineseSimplified"},
            "packetId":self.request
        }))?);
        let ms = stamp() as u64;
        self.transform(&mut bytes, ms)?;
        let response = api::http()?
            .post("https://www.limbuscompanyapi.com/login/SignInAsSteam")
            .timeout(Duration::from_secs(15))
            .header("Content-Type", "application/json")
            .header("Content-Encrypted", ms)
            .header("request-uuid", Uuid::new_v4().to_string())
            .header("request-id", self.request)
            .body(STANDARD.encode(&bytes))
            .send()
            .map_err(|_| anyhow!("无法连接游戏登录服务"))?;
        ensure!(response.status().as_u16() == 200, "游戏登录请求失败");
        let ts = response
            .headers()
            .get("content-encrypted")
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
            .context("游戏登录被拒绝，请检查游戏版本和 Steam 登录状态")?;
        let buf = api::bounded(response)?;
        let mut decoded = Zeroizing::new(
            STANDARD
                .decode(std::str::from_utf8(&buf)?.trim().trim_matches('"'))
                .context("游戏返回格式错误")?,
        );
        self.transform(&mut decoded, ts)?;
        let result: Value = serde_json::from_slice(&decoded).context("无法读取游戏登录结果")?;
        ensure!(
            result["state"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("ok"))
                && result["packetId"] == self.response,
            "游戏登录未通过，请检查版本后重试"
        );
        let ua = &result["result"]["userAuth"];
        Ok(Session {
            uid: ua["uid"].as_u64().context("无效的游戏身份")?,
            auth_code: required(ua, "auth_code")
                .or_else(|_| required(ua, "authCode"))?
                .into(),
            game_version: self.game_version.clone(),
            synchronous_data_version: self.synchronous_data_version,
            login_phase: "STEAM".into(),
            schema_version: "1".into(),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    schema_version: String,
    uid: u64,
    auth_code: String,
    game_version: String,
    synchronous_data_version: u64,
    login_phase: String,
}

#[repr(C)]
#[derive(Default)]
struct Callback {
    user: i32,
    id: i32,
    data: *const u8,
    len: i32,
}

fn request(profile: &Profile) -> Result<Session> {
    let path = dll()?;
    // SAFETY: these are the Windows x64 Steamworks flat API declarations.
    // All symbols are resolved before initialization. Borrowed callback data
    // is copied before FreeLastCallback and the library outlives every call.
    unsafe {
        let lib = Library::load_with_flags(path, 0x00000100 | 0x00000800)
            .context("Steam 组件加载失败")?;
        macro_rules! sym {
            ($fn:ident,$type:ty) => {
                *lib.get::<$type>(concat!(stringify!($fn), "\0").as_bytes())
                    .context("Steam 接口版本不兼容")?
            };
        }
        let init = sym!(SteamAPI_InitFlat, unsafe extern "C" fn(*mut u8) -> i32);
        let shutdown = sym!(SteamAPI_Shutdown, unsafe extern "C" fn());
        let pipe = sym!(SteamAPI_GetHSteamPipe, unsafe extern "C" fn() -> i32);
        let begin = sym!(SteamAPI_ManualDispatch_Init, unsafe extern "C" fn());
        let run = sym!(SteamAPI_ManualDispatch_RunFrame, unsafe extern "C" fn(i32));
        let next = sym!(
            SteamAPI_ManualDispatch_GetNextCallback,
            unsafe extern "C" fn(i32, *mut Callback) -> bool
        );
        let free = sym!(
            SteamAPI_ManualDispatch_FreeLastCallback,
            unsafe extern "C" fn(i32)
        );
        let user = sym!(
            SteamAPI_SteamUser_v023,
            unsafe extern "C" fn() -> *mut c_void
        );
        let online = sym!(
            SteamAPI_ISteamUser_BLoggedOn,
            unsafe extern "C" fn(*mut c_void) -> bool
        );
        let get = sym!(
            SteamAPI_ISteamUser_GetAuthTicketForWebApi,
            unsafe extern "C" fn(*mut c_void, *const i8) -> u32
        );
        let cancel = sym!(
            SteamAPI_ISteamUser_CancelAuthTicket,
            unsafe extern "C" fn(*mut c_void, u32)
        );
        ensure!(
            init([0u8; 1024].as_mut_ptr()) == 0,
            "Steam 初始化失败，请启动 Steam 并登录"
        );
        let user = user();
        let pipe = pipe();
        begin();
        let handle = if !user.is_null() && online(user) {
            get(user, c"limbus_auth".as_ptr())
        } else {
            0
        };
        let result = (|| {
            ensure!(handle != 0, "请先登录 Steam");
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut msg = Callback::default();
            while Instant::now() < deadline {
                run(pipe);
                while next(pipe, &mut msg) {
                    let mut ticket = None;
                    if msg.id == 168 && !msg.data.is_null() && (12..=4096).contains(&msg.len) {
                        let data = std::slice::from_raw_parts(msg.data, msg.len as usize);
                        let n = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
                        if data[..4] == handle.to_le_bytes()
                            && data[4..8] == 1u32.to_le_bytes()
                            && (1..=2560).contains(&n)
                            && n + 12 <= data.len()
                        {
                            ticket = Some(Zeroizing::new(data[12..12 + n].to_vec()));
                        }
                    }
                    free(pipe);
                    if let Some(bytes) = ticket {
                        return profile.exchange(&bytes);
                    }
                }
                thread::sleep(Duration::from_millis(50));
            }
            bail!("等待 Steam 登录超时")
        })();
        if handle != 0 {
            cancel(user, handle);
        }
        shutdown();
        result
    }
}

// The helper is not a command-line export interface. Only a supervising
// instance of this executable, with private pipes, may request a session.
fn valid_parent() -> bool {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return false;
        }
        let _snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(raw, &mut entry) == 0 {
            return false;
        }
        while entry.th32ProcessID != std::process::id() {
            if Process32NextW(raw, &mut entry) == 0 {
                return false;
            }
        }
        let parent = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            entry.th32ParentProcessID,
        );
        if parent.is_null() {
            return false;
        }
        let _parent = OwnedHandle::from_raw_handle(parent);
        let mut image = vec![0u16; 32768];
        let mut size = image.len() as u32;
        if QueryFullProcessImageNameW(parent, 0, image.as_mut_ptr(), &mut size) == 0 {
            return false;
        }
        let path = PathBuf::from(OsString::from_wide(&image[..size as usize]));
        std::env::current_exe().is_ok_and(|exe| exe == path)
    }
}

pub fn child_main() -> i32 {
    if !valid_parent() {
        return 2;
    }
    let input = std::io::stdin();
    let Ok(profile) = serde_json::from_reader::<_, Profile>(input.lock().take(16384)) else {
        return 2;
    };
    let result = request(&profile).map_err(|err| err.to_string());
    let out = std::io::stdout();
    if serde_json::to_writer(out.lock(), &result).is_ok() {
        0
    } else {
        3
    }
}

// Canonical field order and ASCII escaping follow the service contract.
fn verify_profile(p: &Value, l: &Value) -> Result<()> {
    use std::collections::BTreeMap;
    fn ascii(value: &str) -> String {
        let mut result = String::new();
        for c in value.encode_utf16() {
            if c >= 127 {
                result.push_str(&format!("\\u{c:04x}"));
            } else {
                result.push(c as u8 as char);
            }
        }
        result
    }
    fn check(source: &Value, canonical: &str) -> Result<()> {
        let hash = sha2::Sha256::digest(ascii(canonical).as_bytes());
        ensure!(
            required(source, "content_hash")? == format!("sha256:{hash:x}"),
            "服务协议校验失败，请重试"
        );
        Ok(())
    }
    let quote = |s: &str| Value::String(s.into()).to_string();
    check(
        l,
        &format!(
            r#"{{"xor_source":{},"base64_source":{}}}"#,
            quote(required(l, "xor_source")?),
            quote(required(l, "base64_source")?)
        ),
    )?;
    let mut ids = BTreeMap::new();
    for (key, pair) in p["packet_ids"].as_object().context("缺少协议编号")? {
        ids.insert(
            key,
            [
                pair["request"].as_u64().context("无效请求编号")?,
                pair["response"].as_u64().context("无效响应编号")?,
            ],
        );
    }
    check(
        p,
        &format!(
            r#"{{"profile_id":{},"game_version":{},"synchronous_data_version":{},"packet_ids":{}}}"#,
            quote(required(p, "profile_id")?),
            quote(required(p, "game_version")?),
            p["synchronous_data_version"],
            serde_json::to_string(&ids)?
        ),
    )
}

fn job(child: &Child) -> Result<OwnedHandle> {
    // Closing the last job handle also tears down a blocked Steam process if
    // Neo crashes. The child waits for stdin until it is inside this job.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        ensure!(!handle.is_null(), "无法创建隔离进程组");
        let owner = OwnedHandle::from_raw_handle(handle);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32
            ) != 0
                && AssignProcessToJobObject(handle, child.as_raw_handle()) != 0,
            "无法隔离 Steam 验证进程"
        );
        Ok(owner)
    }
}
pub fn acquire(api: &mut api::Api, allow_running: bool) -> Result<Session> {
    let profile = Profile::fetch(api)?;
    let (game, steam) = processes()?;
    ensure!(steam, "请先启动 Steam");
    ensure!(!game || allow_running, "请先退出游戏，再进行 Steam 验证");
    dll()?;
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("steam_appid.txt"), "1973530")?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--mirror-steam")
        .current_dir(dir.path())
        .env("SteamAppId", "1973530")
        .env("SteamGameId", "1973530")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()?;
    let result = (|| {
        let _job = job(&child)?;
        let out = child.stdout.take().context("验证管道不可用")?;
        let reader = thread::spawn(move || {
            let mut bytes = Zeroizing::new(Vec::<u8>::new());
            out.take(8193).read_to_end(&mut bytes)?;
            std::io::Result::Ok(bytes)
        });
        child
            .stdin
            .take()
            .context("验证输入不可用")?
            .write_all(&serde_json::to_vec(&profile)?)?;
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "Steam 验证进程异常退出");
                break;
            }
            ensure!(Instant::now() < deadline, "Steam 验证超时");
            thread::sleep(Duration::from_millis(50));
        }
        let bytes = reader.join().map_err(|_| anyhow!("读取验证结果失败"))??;
        ensure!(bytes.len() <= 8192, "验证结果过大");
        let session = serde_json::from_slice::<Result<Session, String>>(&bytes)
            .map_err(|_| anyhow!("验证结果无效"))?
            .map_err(|e| anyhow!("{e}"))?;
        ensure!(
            session.uid > 0
                && (1..=512).contains(&session.auth_code.len())
                && session.login_phase == "STEAM"
                && session.schema_version == "1"
                && session.game_version == profile.game_version
                && session.synchronous_data_version == profile.synchronous_data_version,
            "无效的 Steam 登录结果"
        );
        Ok(session)
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_process() -> Result<()> {
        if let Some(mode) = std::env::var_os("NEO_ISOLATION_FIXTURE") {
            assert!(valid_parent());
            let mut ready = [0u8; 1];
            std::io::stdin().read_exact(&mut ready)?;
            if mode == "block" {
                std::io::stdout().write_all(b"fixture-ready\n")?;
                thread::sleep(Duration::from_secs(60));
            }
            return Ok(());
        }
        for mode in ["ok", "block"] {
            let mut child = Command::new(std::env::current_exe()?)
                .args(["--exact", "mirror::steam::tests::isolated_process"])
                .env("NEO_ISOLATION_FIXTURE", mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .creation_flags(0x08000000)
                .spawn()?;
            let group = job(&child)?;
            child.stdin.take().unwrap().write_all(&[1])?;
            if mode == "block" {
                use std::io::{BufRead, BufReader};
                let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
                assert!(lines.any(|line| line.is_ok_and(|s| s.ends_with("fixture-ready"))));
                assert!(child.try_wait()?.is_none());
                let start = Instant::now();
                drop(group);
                // Closing the last Windows job handle can report exit code 0.
                // What matters is termination of the blocked process.
                child.wait()?;
                assert!(start.elapsed() < Duration::from_secs(10));
            } else {
                assert!(child.wait()?.success());
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "explicit read-only production protocol compatibility check"]
    fn published_contract() -> Result<()> {
        let mut api = api::Api::new()?;
        api.capabilities()?;
        let _profile = Profile::fetch(&mut api)?;
        Ok(())
    }
}
