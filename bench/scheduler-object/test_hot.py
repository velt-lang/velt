"""Run after speed.sh. Check both versions emitted before clang gets the object."""
from pathlib import Path
import re
import unittest

import hot


class Definitions(unittest.TestCase):
    def test_present_and_each_required(self):
        found = 0
        for path in Path("hooks-fast").glob("*.ll"):
            text = path.read_text()
            if "velt_hook_sched_block_on" not in text:
                continue
            found += 1
            bodies = dict.fromkeys(re.findall(r"^define [^@\n]+(" + hot.symbols + r")\(", text, re.M))
            hot.validate(bodies, True)
            for name in hot.required(True):
                with self.subTest(path=path, name=name):
                    without = bodies.copy()
                    without.pop(name)
                    with self.assertRaisesRegex(ValueError, "missing scheduler definitions"):
                        hot.validate(without, True)
        self.assertEqual(found, 2)


if __name__ == "__main__":
    unittest.main()
