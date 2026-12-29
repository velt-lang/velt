# Parallel pass trial

Build one release compiler with this branch. Use four cores and an installed layout including the warm-up programs. `TRIAL_MIN` is the minimum weight for a parallel pass. The default is 2000. `TRIAL_POOL=1` reuses workers between passes of a check. `TRIAL_TRACE=1` prints each pass's weight and time. Leave it unset during timing. All three are private to the trial.

Run on Linux in a fresh directory, with ROOT set to the absolute path of the unpacked package, REPO to its sources, WORK to a new scratch directory, SERVICE to a generated service directory with main.velt and its siblings, and VELT_ZIG to the pinned Zig. The first command warms the home, verifies the scheduler hit, and records the weights and thread starts for each program. Run it before measuring. Run the dev test separately. The clock rows in CSV give individual turns in randomized order. The first two cases use the same settings to estimate noise.

```sh
python3 trial.py prep
ONLY=readFile,regex,order,hello,wordfreq WEIGHT=150000 python3 trial.py run 15
ONLY=service WEIGHT=150000 python3 trial.py check 7
WEIGHT=150000 python3 trial.py dev
```

The service is checked without linking. Other programs get a debug build after a one-line edit. Set STRACE to use another path for strace. Use a quiet machine for clock rows. Use a separate process group with a timeout for each command.
