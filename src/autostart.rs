//! ログオン時の自動起動。
//!
//! 管理者権限が必要なアプリは `Run` キーからは起動できないため、タスクスケジューラに登録する。
//! タスクは UAC の確認なしで管理者権限を得る。利用者の権限で書き換えられる場所の exe を
//! 登録すると権限昇格に使われるため、Program Files にコピーしたものを起動する。

use crate::{
    launch::{ExeImage, DATA_DIR_ARG},
    state::Registration,
    system::{
        powershell_literal, process_user, program_files, run_powershell, session_user,
        PowerShellError,
    },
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
    /// 登録すると、画面を使っている利用者ではなく、管理者アカウントのログオンで起動してしまう。
    #[error(
        "ログオン中の利用者({0})とは別の管理者アカウントで実行しているため、自動起動を使えません"
    )]
    OtherSessionUser(String),
    #[error("この PC の別の利用者が自動起動を登録しています")]
    RegisteredByOtherUser,
}

/// Program Files にコピーする exe。
pub enum Source {
    /// 利用者が置いた exe から動いている。読み込めなければ、自動起動だけを使えない。
    Portable(io::Result<ExeImage>),
    /// すでにコピーされた exe から動いている。
    InstalledCopy,
}

pub struct Autostart {
    /// タスクと `Run` キーの値の名前。
    name: String,
    /// タスクが起動する exe。
    installed_exe: PathBuf,
    source: Source,
    data_dir: PathBuf,
}

/// タスクが起動する exe の場所。
pub fn installed_exe() -> io::Result<PathBuf> {
    Ok(program_files()?.join(NAME).join(format!("{NAME}.exe")))
}

impl Autostart {
    pub fn new(installed_exe: PathBuf, source: Source, data_dir: PathBuf) -> Self {
        Self {
            name: NAME.to_owned(),
            installed_exe,
            source,
            data_dir,
        }
    }

    pub async fn registration(&self) -> Result<Registration, AutostartError> {
        let name = powershell_literal(&self.name);
        let arguments = powershell_literal(&self.arguments());
        let script = format!(
            "$task = Get-ScheduledTask -TaskName {name} -TaskPath '\\' -ErrorAction SilentlyContinue
if ($task) {{
    $owner = $task.Principal.UserId
    if ($owner -notlike 'S-1-*') {{
        try {{
            $account = [System.Security.Principal.NTAccount]$owner
            $owner = $account.Translate([System.Security.Principal.SecurityIdentifier]).Value
        }} catch {{ }}
    }}
    $registered = $task.Actions[0].Arguments
    if ($owner -ne [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value) {{ 'OTHER_USER' }}
    elseif ($task.State -eq 'Disabled') {{ 'DISABLED' }}
    elseif ($registered -eq {arguments}) {{ 'HERE' }}
    elseif ($registered -match '\"(.+?)\\\\*\"$' -and
        (Test-Path -LiteralPath \"$($Matches[1])\\\" -PathType Container)) {{ 'ELSEWHERE' }}
    else {{ 'FOLDER_MISSING' }}
}} elseif (Get-ItemProperty -Path '{RUN_KEY}' -Name {name} -ErrorAction SilentlyContinue) {{ 'RUN_KEY' }}
else {{ 'NONE' }}
exit 0"
        );
        match run_powershell(&script).await?.trim() {
            "OTHER_USER" => Ok(Registration::OtherUser),
            "DISABLED" => Ok(Registration::Disabled),
            "HERE" => Ok(Registration::Here),
            "ELSEWHERE" => Ok(Registration::Elsewhere),
            "FOLDER_MISSING" => Ok(Registration::FolderMissing),
            "RUN_KEY" => Ok(Registration::LegacyRunKey),
            "NONE" => Ok(Registration::None),
            other => Err(AutostartError::UnexpectedOutput(other.to_owned())),
        }
    }

    /// 起動時に、このフォルダーの登録を現在の exe に合わせる。更新前の登録を返す。
    /// ほかのフォルダーや利用者の登録と、利用者が無効にした登録は変えない。
    pub async fn refresh(&self) -> Result<Registration, AutostartError> {
        let registration = self.registration().await?;
        let outdated = match registration {
            Registration::Here => matches!(self.source, Source::Portable(_)),
            Registration::FolderMissing => true,
            Registration::LegacyRunKey => other_session_user().is_none(),
            Registration::None
            | Registration::Elsewhere
            | Registration::Disabled
            | Registration::OtherUser => false,
        };
        if outdated {
            self.enable().await?;
        }
        Ok(registration)
    }

    pub async fn enable(&self) -> Result<(), AutostartError> {
        if let Some(user) = other_session_user() {
            return Err(AutostartError::OtherSessionUser(user));
        }
        if self.registration().await? == Registration::OtherUser {
            return Err(AutostartError::RegisteredByOtherUser);
        }
        self.install().map_err(AutostartError::Copy)?;
        let result = self.register().await;
        // 登録に失敗したのに exe だけを残さない。以前の登録が生きているなら、それが使う
        if result.is_err() && matches!(self.registration().await, Ok(Registration::None)) {
            self.uninstall().ok();
        }
        result
    }

    pub async fn disable(&self) -> Result<(), AutostartError> {
        if self.registration().await? == Registration::OtherUser {
            return Err(AutostartError::RegisteredByOtherUser);
        }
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

    fn arguments(&self) -> String {
        format!(
            "{DATA_DIR_ARG} {}",
            quote_argument(&self.data_dir.to_string_lossy())
        )
    }

    async fn register(&self) -> Result<(), AutostartError> {
        let name = powershell_literal(&self.name);
        let exe = powershell_literal(&self.installed_exe.to_string_lossy());
        let arguments = powershell_literal(&self.arguments());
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

    fn install(&self) -> io::Result<()> {
        let target = &self.installed_exe;
        let image = match &self.source {
            Source::Portable(Ok(image)) => image,
            Source::Portable(Err(e)) => return Err(io::Error::new(e.kind(), e.to_string())),
            // 実行中に無効化した直後なら、退避した自分自身を戻す
            Source::InstalledCopy if target.exists() => return Ok(()),
            Source::InstalledCopy => return fs::rename(self.retired_exe(), target),
        };
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        image.copy_to(target)?;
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

/// 画面を使っている利用者が、このプロセスの利用者と異なるなら、その名前を返す。
fn other_session_user() -> Option<String> {
    let process = process_user().ok()?;
    session_user().filter(|session| !session.eq_ignore_ascii_case(&process))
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

    struct Fixture {
        root: PathBuf,
        autostart: Autostart,
    }

    impl Fixture {
        fn new(label: &str) -> Self {
            let id = std::process::id();
            let root = std::env::temp_dir().join(format!("autostart-{label}-{id}"));
            let mut autostart = Autostart::new(
                root.join("Program Files").join("app.exe"),
                Source::InstalledCopy,
                PathBuf::new(),
            );
            autostart.name = format!("{NAME}-{label}-{id}");
            let mut fixture = Self { root, autostart };
            fixture.move_to("it's portable");
            fixture
        }

        /// 別のフォルダーに置いた exe から起動した状態にする。
        fn move_to(&mut self, folder: &str) {
            let data_dir = self.root.join(folder);
            fs::create_dir_all(&data_dir).unwrap();
            let exe = data_dir.join("ping.exe");
            fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
            self.autostart.source = Source::Portable(ExeImage::open(&exe));
            self.autostart.data_dir = data_dir;
        }

        async fn registration(&self) -> Registration {
            self.autostart.registration().await.unwrap()
        }

        async fn run(&self, script: &str) -> String {
            let name = powershell_literal(&self.autostart.name);
            let script = format!("$name = {name}; $run = '{RUN_KEY}'; {script}");
            run_powershell(&script).await.unwrap().trim().to_owned()
        }

        fn remove(self) {
            let Self { root, autostart } = self;
            drop(autostart);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[tokio::test]
    #[ignore = "タスクスケジューラに登録する"]
    async fn registers_and_removes_everything() {
        let fixture = Fixture::new("register");
        let autostart = &fixture.autostart;
        assert_eq!(autostart.refresh().await.unwrap(), Registration::None);
        assert!(!autostart.installed_exe.exists());

        autostart.enable().await.unwrap();
        assert_eq!(fixture.registration().await, Registration::Here);
        assert!(autostart.installed_exe.exists());
        let settings = fixture
            .run(
                "$t = Get-ScheduledTask -TaskName $name; \
                 \"$($t.Principal.RunLevel)|$($t.Settings.ExecutionTimeLimit)|\
                 $($t.Settings.DisallowStartIfOnBatteries)|$($t.Settings.StopIfGoingOnBatteries)\"",
            )
            .await;
        assert_eq!(settings, "Highest|PT0S|False|False");

        autostart.disable().await.unwrap();
        assert_eq!(fixture.registration().await, Registration::None);
        assert!(!autostart.installed_exe.parent().unwrap().exists());
        fixture.remove();
    }

    #[tokio::test]
    #[ignore = "Run キーとタスクスケジューラを変更する"]
    async fn migrates_the_run_key() {
        let fixture = Fixture::new("migrate");
        fixture
            .run(
                "if (-not (Test-Path $run)) { New-Item $run | Out-Null }; \
                 Set-ItemProperty -Path $run -Name $name -Value 'x'",
            )
            .await;
        let autostart = &fixture.autostart;
        assert_eq!(
            autostart.refresh().await.unwrap(),
            Registration::LegacyRunKey
        );
        assert_eq!(fixture.registration().await, Registration::Here);
        autostart.disable().await.unwrap();
        // タスクが優先して報告されるため、Run キーの削除は無効化の後に確かめる
        assert_eq!(fixture.registration().await, Registration::None);
        fixture.remove();
    }

    #[tokio::test]
    #[ignore = "タスクスケジューラに登録する"]
    async fn keeps_registrations_made_elsewhere() {
        let mut fixture = Fixture::new("elsewhere");
        fixture.autostart.enable().await.unwrap();
        let first = fixture.autostart.data_dir.clone();

        fixture.move_to("another");
        fixture.autostart.refresh().await.unwrap();
        assert_eq!(fixture.registration().await, Registration::Elsewhere);

        // 元のフォルダーがなくなれば、移動したとみなして引き継ぐ
        fs::remove_dir_all(first).unwrap();
        assert_eq!(fixture.registration().await, Registration::FolderMissing);
        fixture.autostart.refresh().await.unwrap();
        assert_eq!(fixture.registration().await, Registration::Here);

        fixture
            .run("Disable-ScheduledTask -TaskName $name | Out-Null")
            .await;
        fixture.autostart.refresh().await.unwrap();
        assert_eq!(fixture.registration().await, Registration::Disabled);

        fixture
            .run(
                "$p = New-ScheduledTaskPrincipal -UserId 'S-1-5-18'; \
                 Set-ScheduledTask -TaskName $name -Principal $p | Out-Null",
            )
            .await;
        assert_eq!(fixture.registration().await, Registration::OtherUser);
        assert!(fixture.autostart.enable().await.is_err());
        assert!(fixture.autostart.disable().await.is_err());

        fixture
            .run("Unregister-ScheduledTask -TaskName $name -Confirm:$false")
            .await;
        fixture.remove();
    }

    #[test]
    #[ignore = "再起動時の削除を予約する"]
    fn retires_and_restores_a_running_copy() {
        let mut fixture = Fixture::new("running");
        fixture.autostart.install().unwrap();
        let mut running = std::process::Command::new(&fixture.autostart.installed_exe)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        fixture.autostart.source = Source::InstalledCopy;

        let autostart = &fixture.autostart;
        autostart.uninstall().unwrap();
        let retired = !autostart.installed_exe.exists() && autostart.retired_exe().exists();
        autostart.install().unwrap();
        let restored = autostart.installed_exe.exists() && !autostart.retired_exe().exists();

        running.kill().unwrap();
        running.wait().unwrap();
        fixture.remove();
        assert!(retired && restored);
    }
}
