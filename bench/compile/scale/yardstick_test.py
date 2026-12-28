"""The optimization counts of a debug build that takes functions from the build cache."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import yardstick as y


class CompileTests(unittest.TestCase):
    def measure(self, mode, count, costs=(0, 0), stage="compile"):
        # Only the measured build's count matters. The first and native builds hit the cache.
        def run(cmd, cwd, env, err, out=None):
            cache = count if Path(err).name == "callgrind.err" else "7 of 7 functions"
            Path(err).write_text(f"velt: {stage}  2.001 ms\n"
                                 f"velt: codegen  0.001 ms  ({cache} from the build cache; cpu 0 ms)\n"
                                 "velt: 1 sema rounds\n")
            if out:
                Path(out).touch()
            return 0, 1, 1, 1

        parts = [("passes", 70), ("emit", 20), ("exit", 10)]
        inc = dict(zip([f for _, f in y.OPTIMIZE_PARTS], costs))
        with tempfile.TemporaryDirectory() as work, patch.object(y, "run", run), \
                patch.object(y, "callgrind_parts", return_value=(parts, 0, 0, False)), \
                patch.object(y, "inclusive", return_value=inc):
            return y.measure("velt", "std", mode, 10000, work, 9783, work, False, "0")

    def test_all_kept(self):
        r = self.measure("debug-warm", "7 of 7 functions")
        self.assertEqual(r["stages"], {"optimize: numrep": 0, "optimize: VIR verify": 0,
                                       "codegen": 90, "exit": 10})
        self.assertEqual(r["instructions"], 100)

    def test_missing_names(self):
        for mode, count, stage in [
            ("debug", "7 of 7 functions", "compile"),
            ("debug-warm", "6 of 7 functions", "compile"),
            ("debug-warm", "unknown", "compile"),
            ("debug-warm", "7 of ? functions", "compile"),
            ("debug-warm", "7 of 7 codegen units", "compile"),
            ("debug-warm", "7 of 7 functions", "optimize"),
        ]:
            with self.subTest(mode=mode, count=count, stage=stage):
                with self.assertRaisesRegex(SystemExit, "numrep"):
                    self.measure(mode, count, stage=stage)
        with self.assertRaisesRegex(SystemExit, "VIR verify"):
            self.measure("debug-warm", "7 of 7 functions", (15, 0))

    def test_measured_work_is_counted(self):
        for count in ("6 of 7 functions", "7 of 7 functions"):
            r = self.measure("debug-warm", count, (15, 10))
            self.assertEqual(r["stages"]["codegen"], 65)
            self.assertEqual(r["instructions"], 100)


if __name__ == "__main__":
    unittest.main()
