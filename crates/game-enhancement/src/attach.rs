//! Shared ABI between the desktop loader and the injected native host.
//!
//! Only fixed-width integers and pointers cross the DLL boundary. Variable
//! data (UTF-16 pipe/event names and the JSON attach payload) is copied by
//! the DLL before `NeoGame_AttachV1` returns; the caller's buffers may be
//! released immediately afterwards.
use crate::resolve::{BuildIdentity, Strategy, PARSER_VERSION};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ATTACH_ABI: u32 = 1;
pub const ATTACH_SCHEMA: u32 = 1;

pub const ATTACH_OK: u32 = 0;
pub const ATTACH_ERR_BAD_ARG: u32 = 1;
pub const ATTACH_ERR_BAD_SIZE: u32 = 2;
pub const ATTACH_ERR_BAD_ABI: u32 = 3;
pub const ATTACH_ERR_BAD_PAYLOAD: u32 = 4;
pub const ATTACH_ERR_ALREADY_ATTACHED: u32 = 5;
pub const ATTACH_ERR_GA_MISSING: u32 = 6;
pub const ATTACH_ERR_GA_PATH: u32 = 7;
pub const ATTACH_ERR_BIND_MISSING: u32 = 8;
pub const ATTACH_ERR_BIND_INVALID: u32 = 9;
pub const ATTACH_ERR_HOOK_CONFLICT: u32 = 10;
pub const ATTACH_ERR_THREAD: u32 = 11;
pub const ATTACH_ERR_SESSION_MISMATCH: u32 = 12;
pub const ATTACH_ERR_BUSY: u32 = 13;
pub const ATTACH_ERR_INTERNAL: u32 = 14;

pub fn attach_status_name(code: u32) -> &'static str {
    match code {
        ATTACH_OK => "ok",
        ATTACH_ERR_BAD_ARG => "bad_arg",
        ATTACH_ERR_BAD_SIZE => "bad_size",
        ATTACH_ERR_BAD_ABI => "bad_abi",
        ATTACH_ERR_BAD_PAYLOAD => "bad_payload",
        ATTACH_ERR_ALREADY_ATTACHED => "already_attached",
        ATTACH_ERR_GA_MISSING => "gameassembly_missing",
        ATTACH_ERR_GA_PATH => "gameassembly_path_mismatch",
        ATTACH_ERR_BIND_MISSING => "required_export_missing",
        ATTACH_ERR_BIND_INVALID => "export_target_invalid",
        ATTACH_ERR_HOOK_CONFLICT => "init_hook_conflict",
        ATTACH_ERR_THREAD => "control_thread_failed",
        ATTACH_ERR_SESSION_MISMATCH => "session_mismatch",
        ATTACH_ERR_BUSY => "busy",
        ATTACH_ERR_INTERNAL => "internal_error",
        _ => "unknown_error",
    }
}

/// Remote-call argument block for `NeoGame_AttachV1(const AttachRequestV1*)`.
/// The desktop loader allocates this block plus the pointed-to buffers in the
/// target process.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AttachRequestV1 {
    pub size: u32,
    pub abi: u32,
    pub session_bytes: [u8; 16],
    pub ticket: u64,
    pub pipe_name_utf16: *const u16,
    pub pipe_name_chars: u32,
    pub stop_event_utf16: *const u16,
    pub stop_event_chars: u32,
    pub payload: *const u8,
    pub payload_len: u32,
    pub reserved: u32,
}

impl AttachRequestV1 {
    pub fn size() -> u32 {
        std::mem::size_of::<Self>() as u32
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachBuildIdentity {
    pub ga_sha256: String,
    pub up_sha256: String,
    pub canonical_sha256: String,
    pub pairing_digest: String,
    pub parser_version: u32,
    pub strategy: Strategy,
    pub export_count: u32,
    pub reference_count: u32,
    pub canonical_count: u32,
}

impl From<&BuildIdentity> for AttachBuildIdentity {
    fn from(identity: &BuildIdentity) -> Self {
        Self {
            ga_sha256: identity.ga_sha256.clone(),
            up_sha256: identity.up_sha256.clone(),
            canonical_sha256: identity.canonical_sha256.clone(),
            pairing_digest: identity.pairing_digest.clone(),
            parser_version: identity.parser_version,
            strategy: identity.strategy,
            export_count: identity.export_count,
            reference_count: identity.reference_count,
            canonical_count: identity.canonical_count,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachPayload {
    pub schema: u32,
    pub session_id: String,
    pub build: AttachBuildIdentity,
    /// Standard `il2cpp_*` name -> actual GameAssembly export name.
    pub mapping: BTreeMap<String, String>,
    pub expected_game_dir: String,
    pub bind_timeout_ms: u32,
    pub ready_timeout_ms: u32,
    pub lease_timeout_ms: u32,
}

pub const DEFAULT_BIND_TIMEOUT_MS: u32 = 10_000;
pub const DEFAULT_READY_TIMEOUT_MS: u32 = 180_000;
pub const DEFAULT_LEASE_TIMEOUT_MS: u32 = 3_000;
pub const MAX_BIND_TIMEOUT_MS: u32 = 30_000;
pub const MAX_READY_TIMEOUT_MS: u32 = 600_000;
pub const MAX_LEASE_TIMEOUT_MS: u32 = 60_000;

impl AttachPayload {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| e.to_string())
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let payload: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        payload.validate()?;
        Ok(payload)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != ATTACH_SCHEMA {
            return Err("unsupported payload schema".into());
        }
        if parse_uuid(&self.session_id).is_none() {
            return Err("invalid session id".into());
        }
        if self.build.parser_version != PARSER_VERSION {
            return Err("parser version mismatch".into());
        }
        if self.build.strategy == Strategy::Unknown {
            return Err("unknown build strategy".into());
        }
        if self.build.ga_sha256.len() != 64
            || self.build.up_sha256.len() != 64
            || self.build.canonical_sha256.len() != 64
            || self.build.pairing_digest.len() != 64
            || !self
                .build
                .ga_sha256
                .bytes()
                .chain(self.build.up_sha256.bytes())
                .chain(self.build.canonical_sha256.bytes())
                .chain(self.build.pairing_digest.bytes())
                .all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid build identity digest".into());
        }
        let canonical = crate::resolve::canonical_names();
        if self.mapping.is_empty() || self.mapping.len() > canonical.len() {
            return Err("invalid mapping size".into());
        }
        for (standard, actual) in &self.mapping {
            if !canonical.iter().any(|name| name == standard) {
                return Err("unknown canonical export name".into());
            }
            if actual.is_empty()
                || actual.len() > 256
                || !actual
                    .bytes()
                    .enumerate()
                    .all(|(i, b)| {
                        if i == 0 {
                            b == b'_' || b.is_ascii_alphabetic()
                        } else {
                            b == b'_' || b.is_ascii_alphanumeric()
                        }
                    })
            {
                return Err("invalid actual export name".into());
            }
        }
        let mut actual_names: Vec<&str> = self.mapping.values().map(String::as_str).collect();
        actual_names.sort_unstable();
        actual_names.dedup();
        if actual_names.len() != self.mapping.len() {
            return Err("duplicate actual export name".into());
        }
        if self.expected_game_dir.is_empty() || self.expected_game_dir.len() > 1024 {
            return Err("invalid expected game dir".into());
        }
        if self.bind_timeout_ms == 0
            || self.bind_timeout_ms > MAX_BIND_TIMEOUT_MS
            || self.ready_timeout_ms == 0
            || self.ready_timeout_ms > MAX_READY_TIMEOUT_MS
            || self.lease_timeout_ms < 500
            || self.lease_timeout_ms > MAX_LEASE_TIMEOUT_MS
        {
            return Err("invalid timeout".into());
        }
        Ok(())
    }
}

pub fn pipe_name(session_id: &str) -> String {
    format!(r"\\.\pipe\neo-game-enhancement-{session_id}")
}

pub fn stop_event_name(session_id: &str) -> String {
    format!(r"Local\NeoGameEnhancementStop-{session_id}")
}

/// Formats 16 bytes as a canonical lowercase UUID string.
pub fn format_uuid(bytes: &[u8; 16]) -> String {
    let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Parses a canonical UUID string without pulling uuid into this crate.
pub fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let b = text.as_bytes();
    if b.len() != 36 {
        return None;
    }
    let mut out = [0u8; 16];
    let mut n = 0usize;
    let mut hi: Option<u8> = None;
    for (i, c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if *c != b'-' {
                return None;
            }
            continue;
        }
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => return None,
        };
        if let Some(h) = hi.take() {
            out[n] = (h << 4) | v;
            n += 1;
        } else {
            hi = Some(v);
        }
    }
    (n == 16 && hi.is_none()).then_some(out)
}

/// Copies a NUL-terminated UTF-16 buffer inside a fixed request block.
/// Used by the DLL after validating pointer/length bounds itself.
pub fn read_utf16(ptr: *const u16, chars: u32) -> Option<String> {
    if ptr.is_null() || chars == 0 || chars > 1024 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, chars as usize) };
    String::from_utf16(slice).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_roundtrip() {
        let bytes = [0x12u8; 16];
        let text = format_uuid(&bytes);
        assert_eq!(text.len(), 36);
        assert_eq!(parse_uuid(&text), Some(bytes));
        assert!(parse_uuid("not-a-uuid").is_none());
    }

    #[test]
    fn names_are_stable() {
        let id = "123e4567-e89b-12d3-a456-426614174000";
        assert_eq!(
            pipe_name(id),
            r"\\.\pipe\neo-game-enhancement-123e4567-e89b-12d3-a456-426614174000"
        );
        assert_eq!(
            stop_event_name(id),
            r"Local\NeoGameEnhancementStop-123e4567-e89b-12d3-a456-426614174000"
        );
    }
}
