fn main() {
    println!("cargo:rustc-check-cfg=cfg(windows_store_helper)");
    if std::env::var_os("CARGO_FEATURE_WINDOWS_HELPER").is_some() && std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-gnu") {
        println!("cargo:rustc-cfg=windows_store_helper");
        // The embedded PostgreSQL extension DLL imports its server symbols from this executable.
        println!("cargo:rustc-link-arg-bin=mailcraft-windows-store=-Wl,--export-all-symbols");
        println!("cargo:rustc-link-arg-bin=mailcraft-windows-store=-ladvapi32");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") && std::env::var_os("CARGO_FEATURE_ANDROID_HELPER").is_some() {
        // Signed pgvector and PL/pgSQL libraries resolve PostgreSQL's API in the helper executable.
        println!("cargo:rustc-link-arg-bin=mailcraft-agent-helper=-Wl,--export-dynamic");
    }
}
