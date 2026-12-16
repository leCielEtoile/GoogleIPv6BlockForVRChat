# Google IPv6 Block Tool for VRChat

VRChatなどのアプリケーションでの通信挙動を安定化させるため、GoogleサービスへのIPv6通信のみをブロックし、IPv4通信を優先するWindows用GUIツールです。

## 機能

- **GoogleサービスのIPv6通信を選択的にブロック**
- **シンプルなワンクリック操作**
- **IPv6ブロック状況の確認機能**
- **起動時管理者権限要求**（操作時UAC不要）
- **自動ログ記録**（最大5ファイル保持）
- **システムトレイ対応**
- **新しい版の通知**（起動時と24時間ごとに確認）

## システム要件

- **OS**: Windows 10/11 (x64)

## ダウンロード

[Releases](https://github.com/leCielEtoile/GoogleIPv6BlockForVRChat/releases)から最新版をダウンロードしてください。

### リリースについて

- **リリース版**: `GoogleIPv6BlockForVRChat.exe`（追加ランタイム不要）

## 使用方法

### 基本操作

1. **アプリケーション起動**
   ```
   GoogleIPv6BlockForVRChat.exe を実行
   ```

2. **管理者権限の承認**
   - UAC昇格ダイアログで「はい」をクリック
   - または右クリック「管理者として実行」

3. **初期化**
   - Google IP範囲の自動取得まで待機（数秒）

4. **IPv6ブロック操作**
   - 「有効化」: GoogleサービスへのIPv6通信をブロック
   - 「無効化」: ブロックを解除
   - 「IPv6ブロック確認」: 現在のブロック状況をテスト

### 更新

新しい版が公開されると、画面の下部とWindowsの通知でお知らせします。「ダウンロードページを開く」から最新版を入手し、exeを置き換えてください。自動でのダウンロードや置き換えは行いません。

確認のため、GitHubのAPIに接続します。「更新を確認」を押すと、その場で確認できます。

### トラブルシューティング

- **初期化エラー**: インターネット接続を確認
- **操作失敗**: ログファイル（`Logs`フォルダ内）を確認
- **ブロック確認失敗**: ファイアウォールサービスの状態を確認

## 技術仕様

### アーキテクチャ

- **Rust + gpui**（GUI）
- **tokio**（非同期ランタイム）
- **reqwest**（Google IP範囲の取得、更新の確認）
- **Windows PowerShell**（ファイアウォールルール操作）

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

### バグレポート

Issues にて以下の情報と共にお知らせください：

- **OS バージョン**
- **エラーメッセージ**
- **ログファイル内容**（`Logs`フォルダ内）
- **再現手順**

脆弱性は Issue に書かず、[セキュリティポリシー](SECURITY.md)に従って報告してください。

## ライセンス

BSD 3-Clause License

## 免責事項

このソフトウェアは「現状のまま」提供され、明示的または暗示的な保証はありません。
使用に伴うリスクはすべて使用者が負うものとします。

---

**Google IPv6 Block Tool for VRChat** - VRChatユーザーのためのネットワーク最適化ツール