"""Time the last rename of a debug build on Linux, outside the linker.

    WORK=<empty> python3 bench/build/publish_link.py <readFile executable> [<control> ...]

Each trial starts from the same complete, freshly written file, as after a link.
Time the operation, including cleanup. Each output has its own existing destination.
The unlink case is only a comparison. It would leave the name missing between calls.
"""
import ctypes
import os
from pathlib import Path
import random
import statistics
import sys
import time

renameat2 = ctypes.CDLL(None, use_errno=True).renameat2
renameat2.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
AT_FDCWD = -100
RENAME_EXCHANGE = 2


def exchange(a, b):
    if renameat2(AT_FDCWD, os.fsencode(a), AT_FDCWD, os.fsencode(b), RENAME_EXCHANGE):
        raise OSError(ctypes.get_errno(), "renameat2")


def publish(mode, tmp, dst):
    if mode == "exchange":
        exchange(tmp, dst)
        tmp.unlink()
    else:
        if mode == "unlink":
            dst.unlink()
        tmp.replace(dst)


def main():
    directory = Path(os.environ["WORK"]).resolve()
    directory.mkdir()
    files = [Path(p).read_bytes() for p in sys.argv[1:]]
    samples = {}
    for i, data in enumerate(files):
        for mode in ("rename", "control", "exchange", "unlink"):
            dest = directory / f"{i}-{mode}"
            dest.write_bytes(data)
            samples[i, mode, dest] = []
    tmp = directory / "new"
    for r in range(-2, int(os.getenv("N", "41"))):
        for i, mode, dest in random.sample(list(samples), len(samples)):
            tmp.write_bytes(files[i])
            tmp.chmod(0o755)
            start = time.perf_counter_ns()
            publish(mode, tmp, dest)
            elapsed = time.perf_counter_ns() - start
            if r >= 0:
                samples[i, mode, dest].append(elapsed / 1e6)
            assert not tmp.exists() and dest.read_bytes() == files[i]
    for (i, mode, _), values in samples.items():
        low, _, high = statistics.quantiles(values, n=4)
        print(i, len(files[i]), mode, "best/median and middle half, ms",
              *[round(t, 3) for t in (min(values), statistics.median(values), low, high)])


if __name__ == "__main__":
    main()
