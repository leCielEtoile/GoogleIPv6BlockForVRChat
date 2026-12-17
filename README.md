# Google IPv6 Block Tool for VRChat

VRChatなどのアプリケーションでの通信挙動を安定化させるため、GoogleサービスへのIPv6通信のみをブロックし、IPv4通信を優先するWindows用GUIツールです。

## 機能

- **GoogleサービスのIPv6通信を選択的にブロック**
- **シンプルなワンクリック操作**
- **IPv6ブロック状況の確認機能**
- **起動時管理者権限要求**（操作時UAC不要）
- **ポータブル**（インストール不要。設定とログはexeと同じフォルダーに保存）
- **VRChatとの連動**（VRChatの起動中だけ自動でブロック）
- **Windowsへのログオン時に自動起動**（任意）
- **自動ログ記録**（最大5ファイル保持）
- **システムトレイ対応**
- **新しい版の通知**（起動時と24時間ごとに確認）

## システム要件

- **OS**: Windows 10/11 (x64)

## ダウンロード

[Releases](https://github.com/leCielEtoile/GoogleIPv6BlockForVRChat/releases)から最新版をダウンロードしてください。

| ファイル | 内容 |
|---|---|
| `GoogleIPv6BlockForVRChat-vX.Y.Z.exe` | 本体（追加ランタイム不要） |
| `THIRD-PARTY-LICENSES.txt` | 含まれる第三者ソフトウェアのライセンス |
| `GoogleIPv6BlockForVRChat-vX.Y.Z.cdx.json` | 含まれる部品の一覧（SBOM、CycloneDX形式） |

`THIRD-PARTY-LICENSES.txt`とSBOMは、v2.0.0以前には付属していません。

### 「WindowsによってPCが保護されました」と表示される場合

exeに署名をしていないため、初回の起動時にSmartScreenの警告が出ることがあります。「詳細情報」→「実行」で起動できます。

v2.0.0より後の版は、exeがこのリポジトリでビルドされたものかを[GitHub CLI](https://cli.github.com/)で確認できます。

```
gh attestation verify GoogleIPv6BlockForVRChat-vX.Y.Z.exe --repo leCielEtoile/GoogleIPv6BlockForVRChat
```

## 使用方法

### 基本操作

1. **アプリケーション起動**
   - 設定とログが同じ場所に作られるため、専用のフォルダーにexeを置いて実行

2. **管理者権限の承認**
   - UAC昇格ダイアログで「はい」をクリック
   - または右クリック「管理者として実行」

3. **初期化**
   - Google IP範囲の自動取得まで待機（数秒）

4. **IPv6ブロック操作**
   - 「有効化」: GoogleサービスへのIPv6通信をブロック
   - 「無効化」: ブロックを解除
   - 「IPv6ブロック確認」: 現在のブロック状況をテスト

**ブロックは、アプリを終了しても続きます。** 解除するには「無効化」を押してください。

### 設定

- **OS起動時に自動起動**: ログオンの約10秒後に起動します。管理者権限で起動するため、タスクスケジューラに登録し、exeを`Program Files`にコピーします。オフにすると、どちらも削除します。自動起動を登録できるのは、1台のPCにつき1人です。また、Windowsにログオンしている利用者自身が管理者である必要があります。
- **VRChat起動時に自動ブロック**: VRChatの起動でブロックを有効化し、終了で無効化します。

### 書き込む場所

| 場面 | 場所 |
|---|---|
| 通常の使用 | exeと同じフォルダーの`settings.json`と`Logs` |
| ブロックの有効化 | Windowsファイアウォールの送信規則`Google IPv6 Block For VRChat` |
| 自動起動をオンにしたときだけ | タスクスケジューラの`GoogleIPv6BlockForVRChat`と、`C:\Program Files\GoogleIPv6BlockForVRChat` |

フォルダーを移動しても、設定はそのまま使えます。自動起動がオンの場合は、移動先のexeを一度起動してください。登録が更新されます。元のフォルダーを残したまま別のフォルダーのexeを起動しても、登録は変わりません。

### 更新

新しい版が公開されると、画面の下部とWindowsの通知でお知らせします。自動でのダウンロードや置き換えは行いません。次の手順で更新してください。

1. 「ダウンロードページを開く」から最新版を入手する
2. トレイアイコンの「終了」でアプリを終了する
3. exeを置き換えて起動する（自動起動用のコピーも更新されます）

確認のため、GitHubのAPIに接続します。「更新を確認」を押すと、その場で確認できます。

### アンインストール

1. 「OS起動時に自動起動」をオフにする
2. 「無効化」を押してブロックを解除する
3. アプリを終了し、exeのあるフォルダーを削除する

自動起動で起動したアプリからオフにした場合、`Program Files`のコピーはWindowsの再起動時に削除されます。

先にフォルダーを削除した場合は、管理者のPowerShellで次を実行すると、残ったものを削除できます。

```powershell
Remove-NetFirewallRule -DisplayName 'Google IPv6 Block For VRChat'
Unregister-ScheduledTask -TaskName 'GoogleIPv6BlockForVRChat' -Confirm:$false
Remove-Item "$env:ProgramFiles\GoogleIPv6BlockForVRChat" -Recurse
```

### トラブルシューティング

- **初期化失敗**: ファイアウォールサービスの状態を確認（自動で再試行します。「再試行」ですぐに試せます）
- **IPv6範囲を取得できない**: インターネット接続を確認（有効化するときに取得し直します。ブロックの解除はそのままできます）
- **操作失敗**: ログファイル（`Logs`フォルダ内）を確認
- **「この回線ではIPv6を使えないため、確認できません」**: 問題ありません。ブロックの設定は有効です

## 技術仕様

### アーキテクチャ

- **Rust + gpui**（GUI）
- **tokio**（非同期ランタイム）
- **reqwest**（Google IP範囲の取得、更新の確認）
- **Windows PowerShell**（ファイアウォール規則と自動起動の操作）

### セキュリティ

- **IPv6 CIDR記法バリデーション**
- **起動時管理者権限要求**
- **エラー時の安全な処理中断**

### ログ機能

- **自動ログ記録**: UTC時刻形式（例: `20250701_143022_UTC.log`）
- **ローテーション**: 最大5ファイル保持
- **詳細レベル**: 操作内容、エラー情報、診断データ

## 開発

### 開発環境

- **言語**: Rust (edition 2021)
- **UI**: gpui
- **ターゲット**: Windows x64

### プロジェクト構成

```
GoogleIPv6BlockForVRChat/
├── src/
│   ├── main.rs             # エントリーポイント、多重起動防止、UAC昇格
│   ├── app.rs              # GUIロジック、コマンド/イベントチャネル
│   ├── launch.rs           # 設定とログのフォルダーの決定
│   ├── autostart.rs        # 自動起動（タスクスケジューラ）
│   ├── settings.rs         # 設定の保存
│   ├── process_monitor.rs  # VRChatの検出
│   ├── system.rs           # PowerShellの実行など
│   ├── firewall.rs         # ファイアウォールルール操作（PowerShell経由）
│   ├── google_ip.rs        # Google IP範囲取得・CIDR検証
│   ├── connection_test.rs  # IPv6ブロック確認（実接続テスト）
│   ├── state.rs            # ブロック操作の状態遷移
│   ├── update_check.rs     # 新しい版の確認
│   ├── log_manager.rs      # ログ管理（UTC時刻、ローテーション）
│   └── tray.rs             # システムトレイアイコン・メニュー
├── build.rs                # Windowsリソース埋め込み（winres）
├── manifest.xml            # UAC設定（requireAdministrator）
└── Cargo.toml
```

### 文書

- [バージョンとリリース](docs/RELEASING.md)
- [依存関係の管理](docs/DEPENDENCIES.md)

## 貢献

不具合や要望は[Issues](https://github.com/leCielEtoile/GoogleIPv6BlockForVRChat/issues/new/choose)からお知らせください。

脆弱性は Issue に書かず、[セキュリティポリシー](SECURITY.md)に従って報告してください。

## ライセンス

[BSD 3-Clause License](LICENSE)

## 免責事項

このソフトウェアは「現状のまま」提供され、明示的または暗示的な保証はありません。
使用に伴うリスクはすべて使用者が負うものとします。

---

**Google IPv6 Block Tool for VRChat** - VRChatユーザーのためのネットワーク最適化ツール
