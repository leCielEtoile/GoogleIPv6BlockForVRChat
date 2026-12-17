//! 起動のされ方と、設定とログを置くフォルダーの決定。

use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, Seek},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

/// 自動起動のタスクが、元のフォルダーを伝えるための引数。
pub const DATA_DIR_ARG: &str = "--data-dir";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// 設定とログを置くフォルダー。持ち運べるよう、常に利用者が exe を置いた場所にする。
    pub data_dir: PathBuf,
    /// 自動起動のために Program Files へコピーされた exe から動いている。
    pub is_installed_copy: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// exe の場所を確認できない。
    UnknownLocation,
    /// 自動起動用のコピーが、引数なしで直接起動された。
    InstalledCopyWithoutDataDir,
}

impl Launch {
    pub fn resolve(
        exe: &Path,
        installed_exe: &Path,
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<Self, LaunchError> {
        let is_installed_copy = exe.as_os_str().eq_ignore_ascii_case(installed_exe);
        let data_dir = if is_installed_copy {
            let mut args = args.into_iter().skip_while(|arg| arg != DATA_DIR_ARG);
            args.nth(1)
                .map(PathBuf::from)
                .ok_or(LaunchError::InstalledCopyWithoutDataDir)?
        } else {
            exe.parent()
                .ok_or(LaunchError::UnknownLocation)?
                .to_path_buf()
        };
        Ok(Self {
            data_dir,
            is_installed_copy,
        })
    }
}

/// 実行中の exe の内容。開いている間は、ほかのプログラムが差し替えられない。
pub struct ExeImage(File);

impl ExeImage {
    pub fn open(path: &Path) -> io::Result<Self> {
        const FILE_SHARE_READ: u32 = 1;
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .map(Self)
    }

    pub fn copy_to(&self, target: &Path) -> io::Result<()> {
        let mut source = &self.0;
        source.rewind()?;
        io::copy(&mut source, &mut File::create(target)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_the_exe_from_being_replaced() {
        let dir = std::env::temp_dir().join(format!("exe-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("app.exe");
        std::fs::write(&exe, "original").unwrap();
        let image = ExeImage::open(&exe).unwrap();

        assert!(std::fs::rename(&exe, dir.join("moved.exe")).is_err());
        assert!(std::fs::write(&exe, "replaced").is_err());
        for copy in ["1.exe", "2.exe"] {
            image.copy_to(&dir.join(copy)).unwrap();
            assert_eq!(std::fs::read(dir.join(copy)).unwrap(), b"original");
        }
        drop(image);
        std::fs::remove_dir_all(dir).unwrap();
    }

    const INSTALLED: &str = r"C:\Program Files\App\App.exe";

    fn resolve(exe: &str, args: &[&str]) -> Result<(PathBuf, bool), LaunchError> {
        let args = args.iter().map(OsString::from);
        Launch::resolve(Path::new(exe), Path::new(INSTALLED), args)
            .map(|launch| (launch.data_dir, launch.is_installed_copy))
    }

    #[test]
    fn keeps_data_next_to_a_portable_exe() {
        let expected = Ok((PathBuf::from(r"D:\tools"), false));
        assert_eq!(resolve(r"D:\tools\App.exe", &[]), expected);
        assert_eq!(
            resolve(r"D:\tools\App.exe", &["--data-dir", r"C:\Windows"]),
            expected
        );
    }

    #[test]
    fn uses_the_original_folder_when_started_automatically() {
        assert_eq!(
            resolve(
                &INSTALLED.to_lowercase(),
                &["App.exe", "--data-dir", r"D:\my tools"]
            ),
            Ok((PathBuf::from(r"D:\my tools"), true))
        );
    }

    #[test]
    fn refuses_to_run_the_copy_directly() {
        for args in [&["App.exe"][..], &["App.exe", "--data-dir"]] {
            assert_eq!(
                resolve(INSTALLED, args),
                Err(LaunchError::InstalledCopyWithoutDataDir)
            );
        }
    }
}
