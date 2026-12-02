fn main() {
    // Common controls v6 (the file dialog's TaskDialogIndirect, window
    // subclassing) is loaded when first used, not at start: the app gets v6
    // from its manifest as before, and test programs, which have no
    // manifest, start without it.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg=/DELAYLOAD:comctl32.dll");
        println!("cargo:rustc-link-arg=delayimp.lib");
    }
    tauri_build::build()
}
