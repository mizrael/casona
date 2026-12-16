import io
import json
import time
import unittest
from contextlib import redirect_stdout

import alerts

REPO = "mizrael/casona"
IMAGE = "alexxit/go2rtc:1@sha256:" + "a" * 64
CLEAR = {"as_of": int(time.time()), "high": 0, "critical": 0}


class AlertTests(unittest.TestCase):
    def run_check(self, reports):
        with redirect_stdout(io.StringIO()) as log:
            services = {"go2rtc": {"image": IMAGE}}
            failed = alerts.main(REPO, services, reports, io.StringIO())
        return failed, log.getvalue()

    def test_one_blocker_fails_even_with_partial_coverage(self):
        for key, severity in ((REPO, "high"), (IMAGE, "critical")):
            with self.subTest(key=key):
                failed, log = self.run_check(json.dumps({key: {**CLEAR, severity: 1}}))
                self.assertTrue(failed)
                self.assertIn("::error::", log)
                self.assertIn("1 " + severity, log)
                self.assertIn("mosquitto): not assessed", log)

    def test_clear_repository_does_not_clear_a_changed_pin(self):
        failed, log = self.run_check(json.dumps({REPO: CLEAR, IMAGE[:-1] + "b": CLEAR}))
        self.assertFalse(failed)
        self.assertIn("::notice::Dependabot (repository-wide", log)
        self.assertIn("::warning::Docker Scout (go2rtc): not assessed", log)

    def test_inaccessible_provider_is_not_a_missing_or_clear_report(self):
        failed, log = self.run_check(json.dumps({REPO: None, IMAGE: CLEAR}))
        self.assertFalse(failed)
        self.assertIn("not assessed (provider inaccessible)", log)
        self.assertIn("::notice::Docker Scout (go2rtc): 0 high, 0 critical", log)

    def test_unavailable_reports_never_report_clear(self):
        for reports in (
            "",
            "{",
            json.dumps({REPO: {**CLEAR, "high": False}}),
            json.dumps({IMAGE: {**CLEAR, "as_of": CLEAR["as_of"] - 86400}}),
            json.dumps({IMAGE: {**CLEAR, "as_of": CLEAR["as_of"] + 3600}}),
        ):
            with self.subTest(reports=reports):
                failed, log = self.run_check(reports)
                self.assertFalse(failed)
                self.assertEqual(log.count("::warning::"), 3)


if __name__ == "__main__":
    unittest.main()
