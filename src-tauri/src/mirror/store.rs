//! The standalone Windows client and Neo rotate the same refresh token.
//! Only the mirror worker thread may own the named mutex or touch these files.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
};
use windows_sys::Win32::{Foundation::*, System::Threading::*};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const ENTRY: &str = "service.refresh_token";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const START: &str = "LCTA Neo Mirror";

pub struct Store {
    pub dir: PathBuf,
    entropy: PathBuf,
    lock: Option<OwnedHandle>,
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some(handle) = &self.lock {
            unsafe {
                ReleaseMutex(handle.as_raw_handle());
            }
        }
    }
}

impl Store {
    pub fn acquire() -> Result<Self> {
        let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("找不到本地应用目录")?)
            .join("SeedOfMirror");
        ensure!(dir.is_absolute(), "本地应用目录无效");
        let name: Vec<u16> = "Local\\SeedOfMirrorClient.instance\0"
            .encode_utf16()
            .collect();
        // Both clients must own this mutex for their entire session, not just file IO.
        let lock = unsafe {
            let handle = CreateMutexW(ptr::null(), 0, name.as_ptr());
            ensure!(!handle.is_null(), "无法锁定镜之种登录状态");
            let lock = OwnedHandle::from_raw_handle(handle);
            ensure!(
                matches!(
                    WaitForSingleObject(handle, 0),
                    WAIT_OBJECT_0 | WAIT_ABANDONED
                ),
                "独立镜之种正在运行。请从托盘退出它，再点击重试。"
            );
            lock
        };
        let entropy = std::env::var_os("SOM_STORAGE_ENTROPY_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join("secure/storage.entropy"));
        Ok(Self {
            dir,
            entropy,
            lock: Some(lock),
        })
    }
    #[cfg(test)]
    pub fn sandbox(dir: PathBuf) -> Self {
        Self {
            entropy: dir.join("secure/storage.entropy"),
            dir,
            lock: None,
        }
    }
    fn file(&self) -> PathBuf {
        self.dir.join("secure/service.refresh_token.json")
    }
    fn entropy(&self, create: bool) -> Result<Zeroizing<Vec<u8>>> {
        if create && !self.entropy.try_exists()? && !self.file().try_exists()? {
            let mut bytes = Zeroizing::new(vec![0; 32]);
            use ring::rand::{SecureRandom, SystemRandom};
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| anyhow!("无法初始化安全存储"))?;
            write(&self.entropy, &bytes)?;
        }
        let bytes = Zeroizing::new(
            fs::read(&self.entropy).context("镜之种安全存储不可用，请检查文件权限或恢复备份")?,
        );
        ensure!(bytes.len() == 32, "安全存储损坏，已保留原文件");
        Ok(bytes)
    }
    pub fn refresh(&self) -> Result<Option<Zeroizing<String>>> {
        if !self.file().try_exists()? {
            return Ok(None);
        }
        let data = read(&self.file())?;
        ensure!(data["Name"] == ENTRY, "镜之种凭据格式不符");
        let bytes = STANDARD.decode(required(&data, "CiphertextBase64")?)?;
        let decrypted = Zeroizing::new(crypt_with_entropy(
            &bytes,
            false,
            Some(&self.entropy(false)?),
        )?);
        Ok(Some(Zeroizing::new(
            std::str::from_utf8(&decrypted)?.to_string(),
        )))
    }
    pub fn rotate(&self, value: &str) -> Result<()> {
        let bytes = crypt_with_entropy(value.as_bytes(), true, Some(&self.entropy(true)?))?;
        save(
            &self.file(),
            &json!({"Name":ENTRY,"CiphertextBase64":STANDARD.encode(bytes),"SavedAtUtc":iso(now())}),
        )
    }
    pub fn clear(&self) -> Result<()> {
        if self.file().try_exists()? {
            fs::remove_file(self.file()).context("无法删除当前登录信息")?;
        }
        Ok(())
    }
    pub fn load(&self, file: &str) -> Result<Value> {
        let path = self.dir.join(file);
        if !path.try_exists()? {
            return Ok(json!({}));
        }
        let value = read(&path)?;
        ensure!(value.is_object(), "镜之种配置文件无效");
        Ok(value)
    }
}
pub fn iso(seconds: u64) -> String {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    OffsetDateTime::from_unix_timestamp(seconds as i64)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}
pub fn seconds(value: &Value) -> u64 {
    use time::{format_description::well_known::Rfc3339, OffsetDateTime};
    value
        .as_str()
        .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
        .map_or(0, |t| t.unix_timestamp().max(0) as u64)
}
pub fn autostart() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|k| k.get_value::<String, _>(START))
        .is_ok_and(|s| Some(s) == command().ok())
}
fn command() -> Result<String> {
    Ok(format!(
        "\"{}\" --mirror-background",
        std::env::current_exe()?.display()
    ))
}
pub fn set_start(on: bool) -> Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    if on {
        ensure!(
            key.get_value::<String, _>("SeedOfMirrorClient").is_err(),
            "请先关闭独立客户端的开机自启，避免两个客户端同时启动"
        );
        key.set_value(START, &command()?)?;
    } else if key.get_value::<String, _>(START).is_ok() {
        key.delete_value(START)?;
    }
    Ok(())
}
