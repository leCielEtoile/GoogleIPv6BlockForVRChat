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
import tomllib
from pathlib import Path

# 利用者から見た動作を変えるファイル。変更が未公開なら、パッチとして自動公開しない
BEHAVIOR_PATHS = ["src", "build.rs", "manifest.xml", "assets", ".cargo"]
DEPENDENCY_TABLES = ("dependencies", "build-dependencies")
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


def compatible_version(requirement: str) -> str:
    """互換性のある更新なら同じになる値。`=` で固定したものは、版が変われば必ず異なる。"""
    if not re.fullmatch(r"\d+(\.\d+)*", requirement):
        return requirement
    major, *rest = requirement.split(".")
    return ".".join(["0", *rest[:1]]) if major == "0" else major


def behavior_settings(manifest: str) -> dict[str, object]:
    """Cargo.toml のうち、exe の動作を変え得る設定。互換性のある依存更新では変わらない。"""
    data = tomllib.loads(manifest)
    settings = {
        f"[{table}]": data[table] for table in ("features", "profile") if table in data
    }
    tables = [data, *data.get("target", {}).values()]
    for table, kind in ((t, k) for t in tables for k in DEPENDENCY_TABLES):
        for name, spec in table.get(kind, {}).items():
            spec = {"version": spec} if isinstance(spec, str) else spec
            version = compatible_version(spec.get("version", ""))
            settings[name] = {**spec, "version": version}
    return settings


def manifest_changes(released: str, current: str) -> list[str]:
    old, new = behavior_settings(released), behavior_settings(current)
    return [
        f"Cargo.toml: {key}"
        for key in sorted(old.keys() | new.keys())
        if old.get(key) != new.get(key)
    ]


def plan(
    released: dict[tuple[str, str], str],
    current: dict[tuple[str, str], str],
    unreleased_changes: list[str],
    tag_exists: bool = False,
) -> tuple[str, str]:
    """(action, notes) を返す。"""
    fixed = [text for key, text in sorted(released.items()) if key not in current]
    if not fixed:
        return "none", ""
    if tag_exists:
        # 既存のタグに別のコミットの exe を結び付けてしまい、公開後は直せない
        return "blocked", "\n".join(
            [
                "次の脆弱性は `main` で修正済みですが、公開中の版には残っています。",
                "",
                *fixed,
                "",
                "次の番号のタグが公開されないまま残っているため、自動では公開していません。"
                "失敗した公開をやり直すか、タグを削除してください。",
            ]
        )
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
        audit(str(released_lock)),
        audit("Cargo.lock"),
        changes.splitlines()
        + manifest_changes(
            git("show", f"{latest}:Cargo.toml"),
            Path("Cargo.toml").read_text(encoding="utf-8"),
        ),
        tag_exists=bool(git("tag", "--list", tag).strip()),
    )

    print(f"{latest} -> {action} ({tag})\n{notes}")
    if output := os.environ.get("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as f:
            f.write(f"action={action}\ntag={tag}\nnotes<<NOTES_EOF\n{notes}\nNOTES_EOF\n")


if __name__ == "__main__":
    main()
