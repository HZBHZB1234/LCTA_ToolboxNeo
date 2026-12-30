use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=NEO_GAME_NATIVE_DLL");
    if env::var_os("CARGO_FEATURE_GAME_ENHANCEMENT_EMBEDDED").is_some() {
        assert_eq!(env::var("TARGET").unwrap(), "x86_64-pc-windows-msvc");
        let source =
            PathBuf::from(env::var_os("NEO_GAME_NATIVE_DLL").expect("请用根目录 build.ps1 构建"));
        assert!(source.is_absolute());
        println!("cargo:rerun-if-changed={}", source.display());
        let bytes = fs::read(source).expect("无法读取离线宿主");
        assert!((512..=16 * 1024 * 1024).contains(&bytes.len()) && bytes.starts_with(b"MZ"));
        let pe = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
        assert!(
            pe + 26 <= bytes.len()
                && &bytes[pe..pe + 6] == b"PE\0\0\x64\x86"
                && bytes[pe + 23] & 0x20 != 0
                && bytes[pe + 24..pe + 26] == [0x0b, 0x02],
            "需要 x64 DLL"
        );
        for marker in [
            b"NeoGame_StartV1\0".as_slice(),
            b"NeoGame_AttachV1\0".as_slice(),
        ] {
            assert!(
                bytes.windows(marker.len()).any(|b| b == marker),
                "缺少 V1 入口标记"
            );
        }
        println!(
            "cargo:rustc-env=NEO_GAME_DIGEST={:x}",
            Sha256::digest(&bytes)
        );
        fs::write(
            PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("neo_game_native.dll"),
            bytes,
        )
        .unwrap();
    }
    tauri_build::build()
}
