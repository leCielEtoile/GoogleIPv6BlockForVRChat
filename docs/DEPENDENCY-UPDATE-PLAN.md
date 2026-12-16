# 依存関係の状況と更新手順

## 現状(2026-12-15 時点)

直接依存はすべて最新版(`cargo outdated -R` で確認)。

`cargo audit` の結果は脆弱性 0 件。メンテナンス終了の警告が 2 件ある。

| クレート | 内容 | Windows ビルド | 対応 |
|---|---|---|---|
| ttf-parser 0.25.1 | メンテナンス終了 | 含まれる(gpui の依存) | 修正版なし。gpui 側の対応待ち |
| paste 1.0.15 | メンテナンス終了 | 含まれない | 不要 |

## 必要な環境

- Rust 安定版(1.100.1 で確認済み)。gpui 0.3.0 は 1.94.1 ではコンパイルできない。
- `cargo install --locked cargo-audit cargo-outdated`
- `gh extension install github/gh-actions-lock`(GitHub Actions のロック用)
- WSL 上のファイルを `cargo.exe` でビルドする場合、debug ビルドには `CARGO_INCREMENTAL=0` が必要。

## 更新手順

Dependabot(`.github/dependabot.yml`)が cargo と github-actions の更新 PR を週次で作成する。手動で更新する場合は次の通り。

1. `cargo update`
2. `cargo audit` と `cargo outdated -R`
3. メジャー更新は依存ごとに別ブランチ・別コミットで行う。
4. `cargo build --release --locked` が通ることを確認してからコミットする。
5. 動作確認: 起動、トレイ常駐、自動起動、VRChat 連動、ブロック・解除、接続テスト

gpui は 1.0 未満で破壊的変更があり得るため、`gpui` と `gpui_platform_windows` を同じ版に `=` で固定し、同時に更新する。

## GitHub Actions のロック

ワークフローが使う Action は `.github/workflows/actions.lock` でコミット単位に固定している。このファイルは手で編集しない。

- Dependabot は Action の更新 PR でロックファイルも更新する。
- `uses:` を変更したとき、またはワークフローを追加したときは `gh actions-lock` を実行し、差分をコミットする。
- `dtolnay/rust-toolchain@stable` はブランチ指定のため、Action 側の更新は `gh actions-lock --relock` で取り込む。固定されるのは Action のコードだけで、Rust は常に最新の安定版が入る。
- 検証は `gh actions-lock --verify` で行う。
- `release.yml` はタグの push でのみ動くため、PR の CI では検証されない。
