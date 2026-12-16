//! ログオン時の自動起動。
//!
//! 管理者権限が必要なアプリは `Run` キーからは起動できないため、タスクスケジューラに登録する。
//! タスクは UAC の確認なしで管理者権限を得る。利用者の権限で書き換えられる場所の exe を
//! 登録すると権限昇格に使われるため、Program Files にコピーしたものを起動する。

use crate::{
    launch::{Launch, DATA_DIR_ARG},
    system::{powershell_literal, program_files, run_powershell, PowerShellError},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use thiserror::Error;
use windows::{
    core::HSTRING,
    Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT},
};

const NAME: &str = "GoogleIPv6BlockForVRChat";
const RUN_KEY: &str = r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Debug, Error)]
pub enum AutostartError {
    #[error(transparent)]
    PowerShell(#[from] PowerShellError),
    #[error("PowerShellの出力が想定と異なります: {0}")]
    UnexpectedOutput(String),
    #[error("exe のコピーに失敗しました: {0}")]
    Copy(io::Error),
    #[error("exe のコピーを削除できませんでした: {0}")]
    Remove(io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    None,
    /// v2.0.0 までの登録。実際には起動しない。
    LegacyRunKey,
    Task,
}

pub struct Autostart {
    /// タスクと `Run` キーの値の名前。
    name: String,
    /// タスクが起動する exe。
    installed_exe: PathBuf,
}

impl Autostart {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            name: NAME.to_owned(),
            installed_exe: program_files()?.join(NAME).join(format!("{NAME}.exe")),
        })
    }

    pub fn installed_exe(&self) -> &Path {
        &self.installed_exe
    }

    pub async fn registration(&self) -> Result<Registration, AutostartError> {
        let name = powershell_literal(&self.name);
        let script = format!(
            "if (Get-ScheduledTask -TaskName {name} -TaskPath '\\' -ErrorAction SilentlyContinue) \
             {{ 'TASK' }} \
             elseif (Get-ItemProperty -Path '{RUN_KEY}' -Name {name} -ErrorAction SilentlyContinue) \
             {{ 'RUN_KEY' }} else {{ 'NONE' }}"
        );
        match run_powershell(&script).await?.trim() {
            "TASK" => Ok(Registration::Task),
            "RUN_KEY" => Ok(Registration::LegacyRunKey),
            "NONE" => Ok(Registration::None),
            other => Err(AutostartError::UnexpectedOutput(other.to_owned())),
        }
    }

    /// 登録済みなら、exe のコピーと元のフォルダーの場所を現在のものに更新する。
    /// 更新前の登録を返す。
    pub async fn refresh(&self, launch: &Launch) -> Result<Registration, AutostartError> {
        let registration = self.registration().await?;
        let outdated = match registration {
            Registration::None => false,
            Registration::LegacyRunKey => true,
            Registration::Task => !launch.is_installed_copy,
        };
        if outdated {
            self.enable(launch).await?;
        }
        Ok(registration)
    }

    pub async fn enable(&self, launch: &Launch) -> Result<(), AutostartError> {
        self.install(launch).map_err(AutostartError::Copy)?;
        let result = self.register(&launch.data_dir).await;
        // 登録に失敗したのに exe だけを残さない。以前の登録が生きているなら、それが使う
        if result.is_err() && matches!(self.registration().await, Ok(Registration::None)) {
            self.uninstall().ok();
        }
        result
    }

    pub async fn disable(&self) -> Result<(), AutostartError> {
        let name = powershell_literal(&self.name);
        let script = format!(
            "$ErrorActionPreference = 'Stop'
try {{
    Get-ScheduledTask -TaskName {name} -TaskPath '\\' -ErrorAction SilentlyContinue |
        Unregister-ScheduledTask -Confirm:$false
    Remove-ItemProperty -Path '{RUN_KEY}' -Name {name} -ErrorAction SilentlyContinue
    exit 0 # 値がなくても成功とする
}} catch {{
    Write-Output \"CATCH: $($_.Exception.Message)\"
    exit 1
}}"
        );
        run_powershell(&script).await?;
        self.uninstall().map_err(AutostartError::Remove)
    }

    async fn register(&self, data_dir: &Path) -> Result<(), AutostartError> {
        let name = powershell_literal(&self.name);
        let exe = powershell_literal(&self.installed_exe.to_string_lossy());
        let arguments = powershell_literal(&format!(
            "{DATA_DIR_ARG} {}",
            quote_argument(&data_dir.to_string_lossy())
        ));
        // ログオン直後は通知領域の準備が終わっていないことがあるため、少し遅らせる。
        // 既定では 3 日で停止し、バッテリー駆動時は起動しないため、どちらも解除する。
        let script = format!(
            "$ErrorActionPreference = 'Stop'
try {{
    $user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
    $trigger.Delay = 'PT10S'
    $task = @{{
        TaskName  = {name}
        TaskPath  = '\\'
        Action    = New-ScheduledTaskAction -Execute {exe} -Argument {arguments}
        Trigger   = $trigger
        Principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
        Settings  = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries `
            -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Priority 4
    }}
    Register-ScheduledTask @task -Force | Out-Null
    Remove-ItemProperty -Path '{RUN_KEY}' -Name {name} -ErrorAction SilentlyContinue
    exit 0 # 値がなくても成功とする
}} catch {{
    Write-Output \"CATCH: $($_.Exception.Message)\"
    exit 1
}}"
        );
        run_powershell(&script).await?;
        Ok(())
    }

    fn install(&self, launch: &Launch) -> io::Result<()> {
        let target = &self.installed_exe;
        if launch.is_installed_copy {
            // 実行中に無効化した直後なら、退避した自分自身を戻す
            return if target.exists() {
                Ok(())
            } else {
                fs::rename(self.retired_exe(), target)
            };
        }
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::copy(&launch.exe, target)?;
        fs::remove_file(self.retired_exe()).ok();
        Ok(())
    }

    fn uninstall(&self) -> io::Result<()> {
        let dir = self.installed_exe.parent();
        match fs::remove_file(&self.installed_exe) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                // 実行中の exe は消せないため、名前を変えて Windows の再起動時に消す。
                // 元の名前のままにすると、再び有効化した後の再起動で消えてしまう
                let retired = self.retired_exe();
                fs::rename(&self.installed_exe, &retired)?;
                delete_on_reboot(&retired)?;
                if let Some(dir) = dir {
                    delete_on_reboot(dir)?;
                }
                return Ok(());
            }
        }
        if let Some(dir) = dir {
            // 退避した exe が残っていれば失敗するが、再起動時に消える
            fs::remove_dir(dir).ok();
        }
        Ok(())
    }

    fn retired_exe(&self) -> PathBuf {
        self.installed_exe.with_extension("exe.old")
    }
}

fn delete_on_reboot(path: &Path) -> io::Result<()> {
    unsafe {
        MoveFileExW(
            &HSTRING::from(path),
            windows::core::PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    }?;
    Ok(())
}

/// Windows のコマンドライン引数として引用する。末尾の `\` は閉じの `"` を打ち消すため重ねる。
fn quote_argument(path: &str) -> String {
    let trailing = path.len() - path.trim_end_matches('\\').len();
    format!("\"{path}{}\"", "\\".repeat(trailing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_paths_ending_with_a_backslash() {
        assert_eq!(quote_argument(r"C:\my app"), r#""C:\my app""#);
        assert_eq!(quote_argument(r"D:\"), r#""D:\\""#);
    }

    fn fixture(label: &str) -> (Autostart, Launch, PathBuf) {
        let root = std::env::temp_dir().join(format!("autostart-{label}-{}", std::process::id()));
        let data_dir = root.join("it's portable");
        fs::create_dir_all(&data_dir).unwrap();
        let exe = data_dir.join("ping.exe");
        fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
        let autostart = Autostart {
            name: format!("{NAME}-{label}-{}", std::process::id()),
            installed_exe: root.join("Program Files").join("app.exe"),
        };
        let launch = Launch {
            data_dir,
            exe,
            is_installed_copy: false,
        };
        (autostart, launch, root)
    }

    #[tokio::test]
    #[ignore = "タスクスケジューラに登録する"]
    async fn registers_and_removes_everything() {
        let (autostart, launch, root) = fixture("register");
        assert_eq!(autostart.registration().await.unwrap(), Registration::None);
        autostart.refresh(&launch).await.unwrap();
        assert!(!autostart.installed_exe.exists());

        autostart.enable(&launch).await.unwrap();
        assert_eq!(autostart.registration().await.unwrap(), Registration::Task);
        assert!(autostart.installed_exe.exists());

        let name = powershell_literal(&autostart.name);
        let script = format!(
            "$t = Get-ScheduledTask -TaskName {name}; \
             \"$($t.Principal.RunLevel)|$($t.Settings.ExecutionTimeLimit)|\
             $($t.Settings.DisallowStartIfOnBatteries)|$($t.Settings.StopIfGoingOnBatteries)\""
        );
        let settings = run_powershell(&script).await.unwrap();
        assert_eq!(settings.trim(), "Highest|PT0S|False|False");

        autostart.disable().await.unwrap();
        assert_eq!(autostart.registration().await.unwrap(), Registration::None);
        assert!(!autostart.installed_exe.parent().unwrap().exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    #[ignore = "Run キーとタスクスケジューラを変更する"]
    async fn migrates_the_run_key() {
        let (autostart, launch, root) = fixture("migrate");
        let name = powershell_literal(&autostart.name);
        run_powershell(&format!(
            "if (-not (Test-Path '{RUN_KEY}')) {{ New-Item '{RUN_KEY}' | Out-Null }}
             Set-ItemProperty -Path '{RUN_KEY}' -Name {name} -Value 'x'"
        ))
        .await
        .unwrap();
        assert_eq!(
            autostart.refresh(&launch).await.unwrap(),
            Registration::LegacyRunKey
        );
        assert_eq!(autostart.registration().await.unwrap(), Registration::Task);
        autostart.disable().await.unwrap();
        // タスクが優先して報告されるため、Run キーの削除は無効化の後に確かめる
        assert_eq!(autostart.registration().await.unwrap(), Registration::None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "再起動時の削除を予約する"]
    fn retires_and_restores_a_running_copy() {
        let (autostart, mut launch, root) = fixture("running");
        autostart.install(&launch).unwrap();
        let mut running = std::process::Command::new(&autostart.installed_exe)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        launch.is_installed_copy = true;

        autostart.uninstall().unwrap();
        let retired = !autostart.installed_exe.exists() && autostart.retired_exe().exists();
        autostart.install(&launch).unwrap();
        let restored = autostart.installed_exe.exists() && !autostart.retired_exe().exists();

        running.kill().unwrap();
        running.wait().unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(retired && restored);
    }
}
