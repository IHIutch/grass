"""Exercise startup measurement with both sass-spec fixture formats."""

from importlib import import_module
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

startup = import_module("sass-spec-startup")


class StartupTests(unittest.TestCase):
    def test_overlapping_launches_count_once(self):
        self.assertEqual(startup.covered_ns([(3, 6), (1, 4), (8, 10), (2, 3)]), 7)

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
