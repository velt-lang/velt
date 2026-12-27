"""Apply the same import and fact transformations as the runtime harness."""
import os
from pathlib import Path
import sys
import imports
import word

p = Path(sys.argv[1])
imports.inject(p, Path(os.environ["IMPORT_IN"]), int(os.environ["IMPORT_LIMIT"]))
p.write_text(word.define(p.read_text(), os.environ["FACT_PROGRAM"], os.environ["FACT_VALUE"]))
