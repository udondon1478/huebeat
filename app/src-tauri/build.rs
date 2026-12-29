fn main() {
    // The mock runtime links TaskDialogIndirect into the lib test harness.
    // Only the real app executable receives Tauri's manifest by default.
    #[cfg(all(windows, feature = "update-fixture"))]
    {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }
    tauri_build::build()
}
