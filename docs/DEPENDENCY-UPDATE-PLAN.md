# 依存関係更新・Dependabot 導入計画

cargo が使える環境で作業する。各ステップ完了ごとに `cargo build --release --locked` が通ることを確認してからコミットする。

## 現状(2026-12-06 時点の調査結果)

OSV.dev に `Cargo.lock` を照会した結果。Windows ビルドに含まれる脆弱性・警告は次の通り。

| クレート | 現在 | 内容 | 修正版 |
|---|---|---|---|
| rustls | 0.23.40 | TLS1.3 ハンドシェイク不正受理、鍵交換ダウングレード、TLS 秘密情報の Debug 出力 ほか | 0.23.46 以上 |
| rustls-webpki | 0.103.13 | 失効扱いの中間証明書を受理する可能性 | 0.103.16 以上 |
| webpki-roots | 1.0.7 | 不信任の emSign 中間証明書がルートに含まれる | 1.0.10 以上 |
| tokio | 1.52.1 | `AsyncFd::new` の I/O 安全性違反(本アプリでの影響は低い) | 1.53.3 以上 |
| url | 2.5.8 | 入れ子 `blob:` URL で `Url::origin()` がスタックオーバーフロー | 2.5.9 |
| webbrowser | 1.2.1 | Unix の `BROWSER` 引数インジェクション(Windows 影響なし) | 1.2.2 以上 |
| ttf-parser | 0.25.1 | メンテナンス終了(egui 系の依存) | なし |
| paste | 1.0.15 | メンテナンス終了(egui 系の依存) | なし |

直接依存の最新版: eframe/egui 0.38.0、reqwest 0.13.5、tray-icon 0.28.0、windows 0.101.0(現在は 0.30 / 0.12 / 0.19 / 0.58)。

## ステップ

### 1. Dependabot 導入(完了)

- `.github/dependabot.yml` を追加(cargo と github-actions、週次)。
- eframe と egui は同時に更新する必要があるため、1 グループにまとめる。
- `.github/workflows/build.yml` に `pull_request` トリガーを追加し、Dependabot の PR でもビルドを検証する。
- GitHub 側の設定(手動): Settings → Code security で「Dependabot alerts」と「Dependabot security updates」を有効化する。

### 2. ロックファイルの更新(脆弱性 6 件の解消)

```
cargo update
cargo build --release --locked
cargo test
```

`Cargo.toml` の変更は不要。起動して、トレイ・ファイアウォール操作・Google IP 取得が動くことを確認する。

### 3. 検査ツールの導入と再検査

```
cargo install cargo-audit cargo-outdated
cargo audit
cargo outdated -R
```

ステップ 2 の後に脆弱性が残っていないことを確認する。

### 4. メジャー更新(個別に実施)

更新ごとに別コミット・別 PR とし、API 変更に対応する。

1. `thiserror`, `serde`, `serde_json`, `winres`: `cargo update` で最新化済みのはず。
2. `reqwest` 0.12 → 0.13: TLS 設定(`rustls-tls` の feature 名)の変更に注意。
3. `windows` 0.58 → 0.101: API の変更量が大きい。`Win32_*` feature 名とプロセス・シェル関連の呼び出しを確認する。
4. `tray-icon` 0.19 → 0.28、`eframe`/`egui` 0.30 → 0.38: 同時に更新する。`eframe::run_native` や `egui` の API 変更、`tray-icon` が使うイベントループとの整合を確認する。

更新後は `docs/AI-CONTEXT.md` の Tech Stack(`eframe` + `egui` 0.30 の記載)を実際のバージョンに合わせて直す。

### 5. 動作確認

- `cargo build --release --locked`
- 起動、トレイ常駐、自動起動、VRChat 連動、ブロック・解除、接続テスト
- ttf-parser と paste の警告が解消したかを `cargo audit` で確認する。
