fn main() {
    println!("cargo:rerun-if-env-changed=NEO_GAME_NATIVE_DLL");
    println!("cargo:rustc-check-cfg=cfg(embedded_game_native)");
    if let Some(path) = std::env::var_os("NEO_GAME_NATIVE_DLL") {
        let dll = std::path::PathBuf::from(path)
            .canonicalize()
            .expect("NEO_GAME_NATIVE_DLL must name an existing DLL");
        let meta = dll.metadata().expect("cannot read NEO_GAME_NATIVE_DLL");
        assert!(
            meta.is_file() && meta.len() > 0,
            "empty or invalid NEO_GAME_NATIVE_DLL"
        );
        println!("cargo:rerun-if-changed={}", dll.display());
        println!("cargo:rustc-env=NEO_GAME_NATIVE_DLL={}", dll.display());
        println!("cargo:rustc-cfg=embedded_game_native");
    }
    tauri_build::build()
}
