"""Exercise the report's status protocol without building fuzz targets."""

import contextlib
import io
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import fuzz_report


class FuzzReportTest(unittest.TestCase):
    def test_completed_child_status_requires_matching_fresh_evidence(self):
        for status, artifact, accepted in [
            (0, None, True),
            (77, "crash-control", True),
            (70, "timeout-control", True),
            (71, "oom-control", True),
            (77, None, False),
            (1, "crash-control", False),
            (0, "crash-control", False),
        ]:
            with self.subTest(status=status, artifact=artifact), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                artifacts = root / "artifacts"
                artifacts.mkdir()
                (artifacts / "crash-earlier").touch()

                def child(command, *, timeout, check):
                    self.assertEqual(timeout, 6)
                    self.assertFalse(check)
                    self.assertEqual(command[-2:], ["-max_total_time=2", "-timeout=2"])
                    run = Path(command[2].removeprefix("-artifact_prefix="))
                    if artifact:
                        (run / artifact).write_text("benign fixture")
                    return subprocess.CompletedProcess(command, status)

                with patch.object(fuzz_report.subprocess, "run", side_effect=child):
                    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                        result = fuzz_report.run_target(root / "test", root / "corpus", artifacts, 2)
                self.assertEqual(result, accepted)
                self.assertEqual(len(list(artifacts.glob("run-*/*"))), int(artifact is not None))

    def test_watchdog_is_an_incomplete_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with patch.object(fuzz_report.subprocess, "run", side_effect=subprocess.TimeoutExpired("test", 6)):
                with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as errors:
                    self.assertFalse(fuzz_report.run_target(root / "test", root / "corpus", root / "artifacts", 2))
            self.assertIn("watchdog stopped an incomplete run", errors.getvalue())

    def test_failed_build_does_not_run_child(self):
        with patch.dict(fuzz_report.os.environ, {"RUSTC": "test-rustc"}):
            with patch.object(fuzz_report.subprocess, "check_output", side_effect=["lex\n", "host: test-host\n"]):
                with patch.object(fuzz_report.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "build")):
                    with patch.object(fuzz_report, "run_target") as run_target:
                        with self.assertRaises(subprocess.CalledProcessError):
                            fuzz_report.main(2, "lex")
                        run_target.assert_not_called()


if __name__ == "__main__":
    unittest.main()
