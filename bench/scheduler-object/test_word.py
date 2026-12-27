"""After speed.sh word, fail compilation on a missing or inconsistent word."""
import shutil
import signal
import unittest

import runs
import word
from build import env, root, run
from rule import build, halves, selected


class Handover(unittest.TestCase):
    def test_program_supplies_one_checked_word(self):
        signal.signal(signal.SIGALRM, runs.expired)
        for name, value in (("channel_pipeline", "1"), ("chan_wake", "0")):
            expected = str(word.answer(name))
            self.assertEqual(value, expected)
            half = selected(runs.work / (name + "-full"), halves("fast"))
            self.assertIsNotNone(half)
            for wrong in ("", str(1 - int(value))):
                log = root / ("break-word-" + name + "-" + wrong + ".log")
                ir = root / (log.stem + "-ir")
                home = root / (log.stem + "-home")
                if not home.exists():
                    shutil.copytree(root / "warm", home, symlinks=True)
                e = env("B", home, ir)
                e.update(IMPORT_IN=str(root / "hooks-word" / half), IMPORT_LIMIT="320",
                         FACT_PROGRAM=name, FACT_VALUE=wrong)
                src = runs.rows[name]
                with self.assertRaises(RuntimeError):
                    run([root / "word/bin/veltc", "build", "--release", src, "-o", ir / "test"],
                        e, src.parent, log)
                self.assertIn("missing or wrong value for handedRejections", log.read_text())
            path = build(name, 320, half, halves("word"))
            self.assertEqual(runs.sample(name, path)[1],
                             runs.sample(name, runs.work / (name + "-base"))[1])
            files = (path.parent / (path.name + "-ir")).glob("*.ll")
            line = f"{word.symbol} = hidden constant i8 {value}"
            self.assertEqual(1, sum(p.read_text().count(line) for p in files))


if __name__ == "__main__":
    unittest.main()
