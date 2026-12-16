# exe を実際に起動し、画面の表示、初期化、正常終了までを確認する。
# 管理者権限で実行すること。ファイアウォールの設定は変更しない。
# -IncludeAutostart を付けると、自動起動の登録と、登録されたタスクからの起動も確認する。
# タスクスケジューラ、Run キー、Program Files を変更するため、使い捨ての環境でのみ付けること。
param(
    [Parameter(Mandatory)][string]$Exe,
    [switch]$IncludeAutostart
)

$ErrorActionPreference = 'Stop'
$name = 'GoogleIPv6BlockForVRChat'
$Exe = (Resolve-Path $Exe).ProviderPath

$text = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($Exe))
foreach ($required in 'requireAdministrator', 'Microsoft.Windows.Common-Controls') {
    if (-not $text.Contains($required)) { throw "マニフェストに $required がありません" }
}

$root = Join-Path ([System.IO.Path]::GetTempPath()) "smoke-$([guid]::NewGuid())"
$dir = "$root/app folder"
# exe のフォルダー以外に書き込まないことを確かめるため、別の場所を作業フォルダーにする
$cwd = "$root/cwd"
New-Item -ItemType Directory $dir, $cwd | Out-Null
$Exe = (Copy-Item $Exe $dir -PassThru).FullName

function Read-AppLog {
    Get-ChildItem "$dir/Logs" -Filter *.log -ErrorAction SilentlyContinue |
        Get-Content -Encoding utf8 -Raw
}

# 起動済みのアプリが初期化を終えるのを待ち、ウィンドウを閉じて終了させる
function Test-App($process, [string]$expectedLog) {
    # 終了後に ExitCode を読めるよう、ハンドルを保持する
    $null = $process.Handle
    try {
        $deadline = (Get-Date).AddSeconds(90)
        do {
            Start-Sleep -Seconds 1
            $process.Refresh()
            $log = "$(Read-AppLog)"
            if ($process.HasExited) { throw "起動直後に終了しました (コード $($process.ExitCode))" }
            # 更新確認は GitHub API の回数制限で失敗し得るため、判定から除く
            $errors = $log -split "`n" | Where-Object { $_ -match 'エラー|ERROR' -and $_ -notmatch '更新確認' }
            if ($errors) { throw 'ログにエラーがあります' }
            $ready = $process.MainWindowHandle -ne 0 -and $log -match 'IPv6範囲取得完了' -and $log -match $expectedLog
        } until ($ready -or (Get-Date) -gt $deadline)
        if (-not $ready) { throw "90 秒以内に初期化が終わりませんでした (ウィンドウ: $($process.MainWindowHandle))" }

        if (-not $process.CloseMainWindow()) { throw 'ウィンドウを閉じられませんでした' }
        if (-not $process.WaitForExit(15000)) { throw 'ウィンドウを閉じても終了しませんでした' }
        if ($process.ExitCode -ne 0) { throw "異常終了しました (コード $($process.ExitCode))" }
    }
    finally {
        Write-Host "--- アプリのログ`n$(Read-AppLog)"
        if (-not $process.HasExited) { $process.Kill() }
    }
}

function Assert-OnlyLogsWritten {
    if (Get-ChildItem $cwd) { throw "作業フォルダーに書き込まれました: $(Get-ChildItem $cwd)" }
    $written = (Get-ChildItem $dir -Exclude (Split-Path $Exe -Leaf)).Name
    if ("$written" -ne 'Logs') { throw "exe のフォルダーに想定外のファイルがあります: $written" }
}

$installed = "$env:ProgramFiles\$name"
Test-App (Start-Process $Exe -WorkingDirectory $cwd -PassThru)
Assert-OnlyLogsWritten
if ($IncludeAutostart -and ((Test-Path $installed) -or (Get-ScheduledTask $name -ErrorAction SilentlyContinue))) {
    throw '自動起動を有効にしていないのに登録されました'
}
Write-Host '起動、初期化、終了を確認しました'
if (-not $IncludeAutostart) { return }

$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
try {
    # v2.0.0 の登録が残っている状態から始める
    if (-not (Test-Path $run)) { New-Item $run | Out-Null }
    Set-ItemProperty $run -Name $name -Value "`"$Exe`""
    Remove-Item "$dir/Logs" -Recurse
    Test-App (Start-Process $Exe -WorkingDirectory $cwd -PassThru) '新しい方式に移行しました'
    if (Get-ItemProperty $run -Name $name -ErrorAction SilentlyContinue) { throw 'Run キーの登録が残っています' }
    Write-Host '自動起動の登録を確認しました'

    Remove-Item "$dir/Logs" -Recurse
    Start-ScheduledTask $name
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Seconds 1
        $process = Get-Process $name -ErrorAction SilentlyContinue
    } until ($process -or (Get-Date) -gt $deadline)
    if (-not $process) { throw "タスクから起動しませんでした (結果: $((Get-ScheduledTaskInfo $name).LastTaskResult))" }
    if ($process.Path -ne "$installed\$name.exe") { throw "想定外の exe が起動しました: $($process.Path)" }
    Test-App $process
    Assert-OnlyLogsWritten
    $written = (Get-ChildItem $installed).Name
    if ("$written" -ne "$name.exe") { throw "Program Files に想定外のファイルがあります: $written" }
    Write-Host '自動起動のタスクからの起動を確認しました'
}
finally {
    Unregister-ScheduledTask $name -Confirm:$false -ErrorAction SilentlyContinue
    Remove-ItemProperty $run -Name $name -ErrorAction SilentlyContinue
    Remove-Item $installed -Recurse -Force -ErrorAction SilentlyContinue
}
