fn main() {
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
