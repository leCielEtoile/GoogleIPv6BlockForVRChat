/// 公開する版の番号。`release.yml` がタグから設定する。未設定なら開発用ビルドとして 0.0.0 になる。
const VERSION_ENV: &str = "APP_VERSION";

fn main() {
    println!("cargo:rerun-if-env-changed={VERSION_ENV}");
    for path in ["build.rs", "manifest.xml", "assets/icon.ico"] {
        if std::path::Path::new(path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }

    let version = std::env::var(VERSION_ENV).unwrap_or_else(|_| "0.0.0".to_owned());
    let parts = parse_version(&version).expect("APP_VERSION は X.Y.Z の形式で指定してください");

    println!("cargo:rustc-env={VERSION_ENV}={version}");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let numeric = parts
            .into_iter()
            .fold(0, |acc, part| (acc << 16) | u64::from(part))
            << 16;
        let mut res = winres::WindowsResource::new();
        res.set_manifest_file("manifest.xml");
        if std::path::Path::new("assets/icon.ico").exists() {
            res.set_icon("assets/icon.ico");
        }
        res.set("FileDescription", "Google IPv6 Block Tool for VRChat");
        res.set("ProductName", "Google IPv6 Block Tool for VRChat");
        res.set("FileVersion", &format!("{version}.0"));
        res.set("ProductVersion", &format!("{version}.0"));
        res.set_version_info(winres::VersionInfo::FILEVERSION, numeric);
        res.set_version_info(winres::VersionInfo::PRODUCTVERSION, numeric);
        res.compile()
            .expect("Windowsリソースのコンパイルに失敗しました");
    }
}

fn parse_version(version: &str) -> Option<[u16; 3]> {
    let parts: Vec<u16> = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}
