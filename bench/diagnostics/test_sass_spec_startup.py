"""Exercise startup measurement with both sass-spec fixture formats."""

from concurrent.futures import Future
from importlib import import_module
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

startup = import_module("sass-spec-startup")


class StartupTests(unittest.TestCase):
    def test_overlapping_launches_count_once(self):
        self.assertEqual(startup.covered_ns([(3, 6), (1, 4), (8, 10), (2, 3)]), 7)

    def test_stopping_early_cancels_queued_fixtures(self):
        completed, queued = Future(), Future()
        completed.set_result([])
        with patch.object(startup.runner, "collect_work", return_value=(["a", "b"], [])), \
                patch.object(startup.runner, "ProcessPoolExecutor") as pool:
            pool.return_value.__enter__.return_value.submit.side_effect = [completed, queued]
            jobs = startup.runner.completed_jobs("spec", max_workers=1)
            self.assertEqual(next(jobs), ("a", completed))
            jobs.close()
            self.assertTrue(queued.cancelled())

    def test_expected_error_and_baseline_cannot_mask_a_crash(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            disk = root / "disk"
            disk.mkdir()
            (disk / "input.scss").write_text('@error "expected";')
            (disk / "error").write_text("expected")
            binary = root / "test-cli"

            def run(action, baseline=()):
                binary.write_text(
                    f"#!{sys.executable}\nimport os, signal, sys, time\n"
                    "print('grass-ready-ns', time.time_ns(), file=sys.stderr, flush=True)\n"
                    + action + "\n"
                )
                binary.chmod(0o755)
                return startup.timed_job(startup.runner.process_disk_test, disk, root,
                                         str(binary), baseline=baseline)

            failures, launches = run("sys.exit(1)")
            self.assertEqual((failures, len(launches)), (0, 1))
            with self.assertRaisesRegex(RuntimeError, "Expected error"):
                run("sys.exit(0)")
            failures, launches = run("sys.exit(0)", {"disk"})
            self.assertEqual((failures, len(launches)), (1, 1))
            with self.assertRaisesRegex(RuntimeError, "Abnormal compiler exit -"):
                run("os.kill(os.getpid(), signal.SIGTERM)", {"disk"})

    def test_failures_before_the_startup_marker(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            disk = root / "disk"
            disk.mkdir()
            css = "a { color: red; }\n"
            (disk / "input.scss").write_text(css)
            (disk / "output.css").write_text(css)
            archive = root / "example.hrx"
            archive.write_text(f"<===> input.scss\n{css}<===> output.css\n{css}")

            fixtures = [(startup.runner.process_disk_test, disk), (startup.runner.process_hrx, archive)]
            for run_fixture, path in fixtures:
                for command, expected in [
                    (None, "Errno 2"),
                    ("exec sleep 30", "TIMEOUT"),
                    ("echo startup-error >&2; exit 17", "Exit 17 before startup marker: startup-error"),
                    ("exit 0", "Missing startup marker"),
                ]:
                    with self.subTest(fixture=path.name, expected=expected):
                        binary = root / "test-cli"
                        if command is None:
                            binary.unlink(missing_ok=True)
                        else:
                            binary.write_text("#!/bin/sh\n" + command + "\n")
                            binary.chmod(0o755)
                        with self.assertRaisesRegex(RuntimeError, expected):
                            startup.timed_job(run_fixture, path, root, str(binary))


if __name__ == "__main__":
    unittest.main()
