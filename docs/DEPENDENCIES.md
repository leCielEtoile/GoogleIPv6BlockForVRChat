# 依存関係の管理

## 現状(2026-12-15 時点)

直接依存はすべて最新版(`cargo outdated -R` で確認)。

`cargo audit` の結果は脆弱性 0 件。メンテナンス終了の警告が 2 件ある。

| クレート | 内容 | Windows ビルド | 対応 |
|---|---|---|---|
| ttf-parser 0.25.1 | メンテナンス終了 | 含まれる(gpui の依存) | 修正版なし。gpui 側の対応待ち |
| paste 1.0.15 | メンテナンス終了 | 含まれない | 不要 |

## 必要な環境

- Rust(版は `rust-toolchain.toml` で固定。rustup が自動で導入する)。gpui 0.3.0 は 1.94.1 ではコンパイルできない。
- `cargo install --locked cargo-audit cargo-outdated`
- `gh extension install github/gh-actions-lock`(GitHub Actions のロック用)
- WSL 上のファイルを `cargo.exe` でビルドする場合、debug ビルドには `CARGO_INCREMENTAL=0` が必要。

## 更新方針

| 依存の更新 | 1.0 以上 | 0.x |
|---|---|---|
| パッチ | CI の成功を確認してマージ | 同左 |
| マイナー | まとめて 1 つの PR にし、CI の成功を確認してマージ | 依存ごとに別 PR にし、動作確認してマージ |
| メジャー | 依存ごとに別 PR にし、動作確認してマージ | 同左(1.0 への更新) |

- Cargo では 0.x のマイナー更新は互換性のない変更として扱われるため、1.0 以上と分ける。
- gpui は CI で画面の崩れを検出できないため、パッチでも動作確認する。
- 脆弱性の修正も同じ基準で扱い、ほかの更新より優先する。

アプリ側のバージョンの付け方は [RELEASING.md](RELEASING.md) を参照。

## 更新手順

Dependabot(`.github/dependabot.yml`)が cargo と github-actions の更新 PR を週次で作成する。手動で更新する場合は次の通り。

1. `cargo update`
2. `cargo audit` と `cargo outdated -R`
3. 更新方針で別 PR とするものは、依存ごとに別ブランチ・別コミットで行う。
4. `cargo build --release --locked` が通ることを確認してからコミットする。
5. 更新方針で必要なものは、動作確認を行う。

gpui は 1.0 未満で破壊的変更があり得るため、`gpui` と `gpui_platform_windows` を同じ版に `=` で固定し、同時に更新する。

## 動作確認

起動、トレイ常駐、自動起動、VRChat 連動、ブロック・解除、接続テスト

## CI で確認すること

`build.yml` は PR と `main` で次を確認する。`main` へのマージには成功が必須。

| 確認 | 防ぐもの |
|---|---|
| `cargo fmt --check` | 整形の差による不要な差分 |
| `cargo clippy -- -D warnings` | 列挙子の対応漏れなど(設定は `Cargo.toml` の `[lints]`) |
| `cargo test -- --include-ignored` | 状態遷移、外部データの解析、設定の互換性、ファイアウォール操作の不具合 |
| `smoke-test.ps1` | 起動、画面の作成、トレイ、HTTPS 通信、終了、マニフェストの不具合 |

テストの exe も管理者権限を要求するため、手元で `cargo test` を実行するときは管理者のターミナルを使う。`--include-ignored` を付けると実際のファイアウォール規則を変更する。

画面の見た目は検出できない。

## GitHub Actions のロック

ワークフローが使う Action は `.github/workflows/actions.lock` でコミット単位に固定している。このファイルは手で編集しない。

- Dependabot は Action の更新 PR でロックファイルも更新する。
- `uses:` を変更したとき、またはワークフローを追加したときは `gh actions-lock` を実行し、差分をコミットする。
- 検証は `gh actions-lock --verify` で行う。
- `release.yml` はタグの push でのみ動くため、PR の CI では検証されない。
