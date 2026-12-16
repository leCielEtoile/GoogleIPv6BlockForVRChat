"""公開中の版と現在のコミットを比べ、脆弱性の修正を公開するかを決める。

使い方: plan_release.py <公開中のタグ>

結果は GITHUB_OUTPUT に action (none / release / blocked)、tag、notes として書き出す。
"""

import json
import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

# 利用者から見た動作を変えるファイル。変更が未公開なら、パッチとして自動公開しない
BEHAVIOR_PATHS = ["src", "build.rs", "manifest.xml", "assets"]
AUDIT = shlex.split(os.environ.get("CARGO_AUDIT", "cargo audit"))


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], check=True, capture_output=True, encoding="utf-8"
    ).stdout


def parse_vulnerabilities(report: str) -> dict[tuple[str, str], str]:
    """(勧告 ID, クレート名) から説明への対応を返す。"""
    return {
        (v["advisory"]["id"], v["package"]["name"]): (
            f"- {v['advisory']['id']}: `{v['package']['name']}` "
            f"{v['package']['version']} — {v['advisory']['title']}"
        )
        for v in json.loads(report)["vulnerabilities"]["list"]
    }


def audit(lockfile: str) -> dict[tuple[str, str], str]:
    # 脆弱性があると終了コードは 1 になる。実行自体の失敗は、JSON を読めないことで検出する
    result = subprocess.run(
        [*AUDIT, "--json", "--file", lockfile], capture_output=True, encoding="utf-8"
    )
    try:
        return parse_vulnerabilities(result.stdout)
    except (json.JSONDecodeError, KeyError) as e:
        sys.exit(f"cargo audit に失敗しました ({e!r}): {result.stderr}")


def next_patch(tag: str) -> str:
    match = re.fullmatch(r"v(\d+)\.(\d+)\.(\d+)", tag)
    if not match:
        sys.exit(f"公開中のタグが vX.Y.Z の形式ではありません: {tag}")
    major, minor, patch = map(int, match.groups())
    return f"v{major}.{minor}.{patch + 1}"


def plan(
    released: dict[tuple[str, str], str],
    current: dict[tuple[str, str], str],
    unreleased_changes: list[str],
) -> tuple[str, str]:
    """(action, notes) を返す。"""
    fixed = [text for key, text in sorted(released.items()) if key not in current]
    if not fixed:
        return "none", ""
    if unreleased_changes:
        lines = [
            "次の脆弱性は `main` で修正済みですが、公開中の版には残っています。",
            "",
            *fixed,
            "",
            "未公開の変更があるため、自動では公開していません。"
            "`docs/RELEASING.md` に従って新しい版を公開してください。",
            "",
            *(f"- `{path}`" for path in unreleased_changes),
        ]
        return "blocked", "\n".join(lines)
    return "release", "\n".join(["## 修正した脆弱性", "", *fixed])


def main() -> None:
    latest = sys.argv[1]
    tag = next_patch(latest)

    released_lock = Path("target/released.lock")
    released_lock.parent.mkdir(exist_ok=True)
    released_lock.write_text(git("show", f"{latest}:Cargo.lock"), encoding="utf-8")

    changes = git("diff", "--name-only", latest, "HEAD", "--", *BEHAVIOR_PATHS)
    action, notes = plan(
        audit(str(released_lock)), audit("Cargo.lock"), changes.splitlines()
    )

    print(f"{latest} -> {action} ({tag})\n{notes}")
    if output := os.environ.get("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as f:
            f.write(f"action={action}\ntag={tag}\nnotes<<NOTES_EOF\n{notes}\nNOTES_EOF\n")


if __name__ == "__main__":
    main()
