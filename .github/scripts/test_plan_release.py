import json
import unittest

from plan_release import manifest_changes, next_patch, parse_vulnerabilities, plan

A = {("RUSTSEC-1", "a"): "- RUSTSEC-1"}
B = {("RUSTSEC-2", "b"): "- RUSTSEC-2"}


class PlanTest(unittest.TestCase):
    def test_does_nothing_without_a_fix(self):
        self.assertEqual(plan({}, {}, []), ("none", ""))
        self.assertEqual(plan(A, A, []), ("none", ""))
        self.assertEqual(plan({}, A, []), ("none", ""))

    def test_releases_and_lists_only_fixed_ones(self):
        action, notes = plan(A | B, B, [])
        self.assertEqual(action, "release")
        self.assertIn("RUSTSEC-1", notes)
        self.assertNotIn("RUSTSEC-2", notes)

    def test_never_releases_unreleased_features(self):
        action, notes = plan(A, {}, ["src/app.rs"])
        self.assertEqual(action, "blocked")
        self.assertIn("src/app.rs", notes)

    def test_never_reuses_an_existing_tag(self):
        self.assertEqual(plan(A, {}, [], tag_exists=True)[0], "blocked")
        self.assertEqual(plan({}, {}, [], tag_exists=True)[0], "none")

    def test_detects_behavior_changes_in_the_manifest(self):
        base = """
            [package]
            version = "0.0.0"
            [dependencies]
            serde = { version = "1.0", features = ["derive"] }
            tray-icon = "0.28"
            gpui = "=0.3.0"
            [target.'cfg(windows)'.dependencies]
            windows = { version = "0.101", features = ["A"] }
            [profile.release]
            lto = true
        """
        for old, new, expected in [
            ('"1.0"', '"1.2"', []),
            ('"0.28"', '"0.28.1"', []),
            ('"0.0.0"', '"0.0.1"', []),
            ('"1.0"', '"2.0"', ["Cargo.toml: serde"]),
            ('"0.28"', '"0.29"', ["Cargo.toml: tray-icon"]),
            ('"=0.3.0"', '"=0.3.1"', ["Cargo.toml: gpui"]),
            ('["A"]', '["A", "B"]', ["Cargo.toml: windows"]),
            ("lto = true", "lto = false", ["Cargo.toml: [profile]"]),
        ]:
            with self.subTest(new=new):
                changed = base.replace(old, new)
                self.assertNotEqual(changed, base)
                self.assertEqual(manifest_changes(base, changed), expected)

    def test_bumps_only_the_patch_number(self):
        self.assertEqual(next_patch("v2.1.9"), "v2.1.10")
        for tag in ("v1.0", "2.1.0", "v2.1.0-rc.1"):
            with self.assertRaises(SystemExit):
                next_patch(tag)

    def test_reads_cargo_audit_report(self):
        report = {
            "vulnerabilities": {
                "list": [
                    {
                        "advisory": {"id": "RUSTSEC-1", "title": "t"},
                        "package": {"name": "a", "version": "1.0.0"},
                    }
                ]
            }
        }
        self.assertEqual(
            parse_vulnerabilities(json.dumps(report)),
            {("RUSTSEC-1", "a"): "- RUSTSEC-1: `a` 1.0.0 — t"},
        )


if __name__ == "__main__":
    unittest.main()
