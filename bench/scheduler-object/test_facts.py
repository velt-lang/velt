"""Exercise the special pair's handover check with real whole-program answers."""
import unittest
import facts


class Selection(unittest.TestCase):
    def test_handover_needs_the_general_pair(self):
        facts.verify("chan_wake")
        for program in ("channel_pipeline", "http_hello"):
            with self.subTest(program=program), self.assertRaises(ValueError):
                facts.verify(program)


if __name__ == "__main__":
    unittest.main()
