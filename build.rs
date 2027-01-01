fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Host applications should resolve the library via their own runpath,
    // even after the build directory has been moved or removed.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo::rustc-link-arg-cdylib=-Wl,-install_name,@rpath/libffgpu.dylib");
    }
}
