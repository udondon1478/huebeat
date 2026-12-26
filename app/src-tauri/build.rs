fn main() {
    println!("cargo:rerun-if-env-changed=HUEBEAT_REVISION");
    let revision = std::env::var("HUEBEAT_REVISION")
        .ok()
        .or_else(|| {
            std::process::Command::new("git")
                .args(["rev-parse", "--short", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=TRIAL_REVISION={revision}");
    tauri_build::build()
}
