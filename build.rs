fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winres::WindowsResource::new();
        res.set_manifest_file("manifest.xml");
        if std::path::Path::new("assets/icon.ico").exists() {
            res.set_icon("assets/icon.ico");
        }
        res.set("FileDescription", "Google IPv6 Block Tool for VRChat");
        res.set("ProductName", "Google IPv6 Block Tool for VRChat");
        res.set("FileVersion", "2.0.0.0");
        res.set("ProductVersion", "2.0.0.0");
        res.compile()
            .expect("Windowsリソースのコンパイルに失敗しました");
    }
}
