import json
import unittest

from plan_release import next_patch, parse_vulnerabilities, plan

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
