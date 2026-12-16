# exe を実際に起動し、画面の表示、初期化、正常終了までを確認する。
# 管理者権限で実行すること。ファイアウォールと自動起動の設定は変更しない。
param([Parameter(Mandatory)][string]$Exe)

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).ProviderPath

$text = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($Exe))
foreach ($required in 'requireAdministrator', 'Microsoft.Windows.Common-Controls') {
    if (-not $text.Contains($required)) { throw "マニフェストに $required がありません" }
}

$root = Join-Path ([System.IO.Path]::GetTempPath()) "smoke-$([guid]::NewGuid())"
$dir = "$root/app"
# exe のフォルダー以外に書き込まないことを確かめるため、別の場所を作業フォルダーにする
$cwd = "$root/cwd"
New-Item -ItemType Directory $dir, $cwd | Out-Null
$Exe = (Copy-Item $Exe $dir -PassThru).FullName
$process = Start-Process $Exe -WorkingDirectory $cwd -PassThru
# 終了後に ExitCode を読めるよう、ハンドルを保持する
$null = $process.Handle

function Read-AppLog {
    Get-ChildItem "$dir/Logs" -Filter *.log -ErrorAction SilentlyContinue |
        Get-Content -Encoding utf8 -Raw
}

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
        $ready = $process.MainWindowHandle -ne 0 -and $log -match 'IPv6範囲取得完了'
    } until ($ready -or (Get-Date) -gt $deadline)
    if (-not $ready) { throw "90 秒以内に初期化が終わりませんでした (ウィンドウ: $($process.MainWindowHandle))" }

    if (-not $process.CloseMainWindow()) { throw 'ウィンドウを閉じられませんでした' }
    if (-not $process.WaitForExit(15000)) { throw 'ウィンドウを閉じても終了しませんでした' }
    if ($process.ExitCode -ne 0) { throw "異常終了しました (コード $($process.ExitCode))" }
    if (Get-ChildItem $cwd) { throw "作業フォルダーに書き込まれました: $(Get-ChildItem $cwd)" }
    $written = (Get-ChildItem $dir -Exclude (Split-Path $Exe -Leaf)).Name
    if ("$written" -ne 'Logs') { throw "exe のフォルダーに想定外のファイルがあります: $written" }
    Write-Host '起動、初期化、終了を確認しました'
}
finally {
    Write-Host "--- アプリのログ`n$(Read-AppLog)"
    if (-not $process.HasExited) { $process.Kill() }
}
