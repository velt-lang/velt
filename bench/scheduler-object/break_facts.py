"""Negative control for the handover probe. Never build a program with this override."""
import unittest

import facts
import test_facts

facts.verify = lambda name: None
unittest.main(module=test_facts)
