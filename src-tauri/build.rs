use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=NEO_GAME_NATIVE_DLL");
    println!("cargo:rustc-check-cfg=cfg(embedded_game_native)");
    if let Some(path) = env::var_os("NEO_GAME_NATIVE_DLL") {
        let dll = PathBuf::from(path)
            .canonicalize()
            .expect("NEO_GAME_NATIVE_DLL must name an existing DLL");
        let meta = dll.metadata().expect("cannot read NEO_GAME_NATIVE_DLL");
        assert!(
            meta.is_file() && meta.len() > 0,
            "empty or invalid NEO_GAME_NATIVE_DLL"
        );
        println!("cargo:rerun-if-changed={}", dll.display());
        let raw = fs::read(dll).expect("cannot read native DLL");
        let packed = zstd::bulk::compress(&raw, 19).expect("cannot compress native DLL");
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        fs::write(out.join("neo_game_native.dll.zst"), packed)
            .expect("cannot write native archive");
        println!("cargo:rustc-env=NEO_GAME_NATIVE_SIZE={}", raw.len());
        println!(
            "cargo:rustc-env=NEO_GAME_NATIVE_SHA256={:x}",
            Sha256::digest(&raw)
        );
        println!("cargo:rustc-cfg=embedded_game_native");
    }
    tauri_build::build()
}
