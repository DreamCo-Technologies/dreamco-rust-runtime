import json
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SUBMISSION = ROOT / "arena" / "submissions" / "vc-log-001"
BINARY = sys.argv[1]


class VCLogRustSubmissionTests(unittest.TestCase):
    def run_payload(self, payload):
        return subprocess.run([BINARY], input=payload, text=True, capture_output=True, check=True)

    def test_mixed_fixture_matches_canonical_output(self):
        source = (SUBMISSION / "fixture.jsonl").read_text(encoding="utf-8")
        expected = json.loads((SUBMISSION / "expected.json").read_text(encoding="utf-8"))
        self.assertEqual(json.loads(self.run_payload(source).stdout), expected)

    def test_nested_optional_values_fail_with_stable_error(self):
        result = self.run_payload('{"event_id":"x","timestamp":"t","event_type":"create","nested":{"x":1}}')
        self.assertEqual(json.loads(result.stdout)["malformed"], [
            {"line": 1, "error": "optional_fields_must_be_scalar"}
        ])


if __name__ == "__main__":
    unittest.main(argv=[sys.argv[0]])


    def test_non_ascii_required_fields_and_unsafe_numbers_are_rejected(self):
        result = self.run_payload(
            '{"event_id":"x\\\\u0001","timestamp":"t","event_type":"create"}\n'
            '{"event_id":"x","timestamp":"t","event_type":"create","count":9007199254740992}'
        )
        payload = json.loads(result.stdout)
        self.assertEqual([row["error"] for row in payload["malformed"]], [
            "required_fields_must_be_nonempty_ascii_strings",
            "optional_fields_must_be_scalar",
        ])
