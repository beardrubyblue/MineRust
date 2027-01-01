fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=assets/valley.png");
    image::open("assets/valley.png")
        .expect("Read launcher landscape")
        .resize(1280, 512, image::imageops::FilterType::Lanczos3)
        .save(out.join("background.png"))
        .expect("Prepare launcher landscape");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // The updater replaces one executable. Embed the tiny std-only watcher
        // so it never needs a separate download or the GUI's DLL dependencies.
        println!("cargo:rerun-if-changed=watch/main.rs");
        println!("cargo:rerun-if-changed=src/game/cause.rs");
        let status = std::process::Command::new(std::env::var_os("RUSTC").unwrap())
            .args([
                "--edition=2024",
                "-Copt-level=z",
                "-Clto=fat",
                "-Ccodegen-units=1",
                "-Cstrip=symbols",
                "-Cpanic=abort",
                "--target",
            ])
            .arg(std::env::var_os("TARGET").unwrap())
            .args(["watch/main.rs", "-o"])
            .arg(out.join("MineRustWatch.exe"))
            .status()
            .expect("Build Windows game watcher");
        assert!(status.success(), "Windows game watcher failed to build");
    }
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/minerust.ico");
        println!("cargo:rerun-if-changed=assets/launcher.rc");
        let version = env!("CARGO_PKG_VERSION");
        let defines = [
            format!("APP_VERSION=\"{version}\""),
            format!("APP_VERSION_NUM={},0", version.replace('.', ",")),
        ];
        embed_resource::compile("assets/launcher.rc", &defines)
            .manifest_required()
            .expect("Compile MineRust icon and version information");
    }
}
