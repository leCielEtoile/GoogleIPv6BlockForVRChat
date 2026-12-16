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

| 更新 | PR の単位 | マージ |
|---|---|---|
| パッチ | まとめて 1 つ | 自動 |
| マイナー(1.0 以上) | まとめて 1 つ | 自動 |
| マイナー(0.x) | 依存ごと | 自動 |
| メジャー | 依存ごと | 動作確認して手動 |
| gpui(種類を問わず) | gpui だけで 1 つ | 動作確認して手動 |
| Rust 本体のパッチ・マイナー | 1 つ | 自動 |
| GitHub Actions | Action ごと | 内容を確認して手動 |

- 自動マージは、必須の CI がすべて成功した場合だけ行われる(`dependabot-auto-merge.yml`)。失敗した PR は残るので手動で対応する。
- gpui は CI で画面の崩れを検出できないため、パッチでも手動にする。
- GitHub Actions は、リリースに使うものを PR の CI で検証できないため手動にする。
- 脆弱性の修正も同じ基準で扱う。自動マージされないものは、ほかの更新より優先して対応する。
- 1.0 以上の依存を追加したときは、`dependabot.yml` の `cargo-minor` にも追加する。
- 自動マージを広げるときは、先にその変更で壊れ得る動作を CI のテストに加える。

アプリ側のバージョンの付け方は [RELEASING.md](RELEASING.md) を参照。

## 更新手順

Dependabot(`.github/dependabot.yml`)が更新 PR を週次で作成する。公開から 3 日未満の版は対象にならない(GitHub の既定)。脆弱性の修正は、週次の予定や待機に関係なく随時作成される。

手動で更新する場合は次の通り。

1. `cargo update`
2. `cargo audit` と `cargo outdated -R`
3. 更新方針で別 PR とするものは、依存ごとに別ブランチ・別コミットで行う。
4. `cargo build --release --locked` が通ることを確認してからコミットする。
5. 更新方針で必要なものは、動作確認を行う。

gpui は 1.0 未満で破壊的変更があり得るため、`gpui` と `gpui_platform_windows` を同じ版に `=` で固定し、同時に更新する。

## 動作確認

起動、トレイ常駐、自動起動、VRChat 連動、ブロック・解除、接続テスト、更新確認

## CI で確認すること

`build.yml` は PR と `main` で検査を行う。`main` へのマージには成功が必須。`build` ジョブは次を確認する。

| 確認 | 防ぐもの |
|---|---|
| `cargo fmt --check` | 整形の差による不要な差分 |
| `cargo clippy -- -D warnings` | 列挙子の対応漏れなど(設定は `Cargo.toml` の `[lints]`) |
| `cargo test -- --include-ignored` | 状態遷移、外部データの解析、設定の互換性、版の比較、通知、ファイアウォール操作、自動起動の登録の不具合 |
| `smoke-test.ps1` | 起動、画面の作成、トレイ、HTTPS 通信、終了、マニフェスト、保存先、自動起動の登録とタスクからの起動の不具合 |

`dependencies` ジョブは次を行う。これもマージに必須。

- `cargo deny` で、許可したライセンスであることと、crates.io から入手していることを確認する。許可するライセンスを増やすときは、`deny.toml` と `about.toml` の両方に加える。
- SBOM とライセンス本文を生成する。

このジョブで使うツールの版は `build.yml` に固定している。Dependabot は更新しないため、手動で上げる。

テストの exe も管理者権限を要求するため、手元で `cargo test` を実行するときは管理者のターミナルを使う。`--include-ignored` を付けると実際のファイアウォール規則と自動起動の登録を変更する。

画面の見た目は検出できない。

## GitHub Actions のロック

ワークフローが使う Action は `.github/workflows/actions.lock` でコミット単位に固定している。このファイルは手で編集しない。

- Dependabot は Action の更新 PR でロックファイルも更新する。
- `uses:` を変更したとき、またはワークフローを追加したときは `gh actions-lock` を実行し、差分をコミットする。
- 検証は `gh actions-lock --verify` で行う。
- `release.yml` の公開ジョブは PR の CI では動かない。変更したら[公開処理の構成](RELEASING.md#公開処理の構成)の手順で試す。
