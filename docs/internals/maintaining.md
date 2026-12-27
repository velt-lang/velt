# Maintaining Velt

How the project is run day to day: planning work, reviewing and merging pull requests, keeping
`main` green and fast. Written for maintainers, human or AI. Contributors only need
[CONTRIBUTING.md](../../CONTRIBUTING.md).

## Principles (decide with these)

1. **A modern TypeScript without the funky stuff inherited from JavaScript.** Look exactly like
   TypeScript where TypeScript already solved a problem, so TypeScript developers are productive
   at once and valid TypeScript runs as it does in Node. But Velt is a native backend language,
   not a way to compile to JavaScript: TypeScript is the starting point, not the limit. Add
   Velt-only features wherever they make programs substantially faster (integer widths,
   `shared`, `extend`, and more to come), as opt-ins layered on the TypeScript-compatible core.
   Never copy JavaScript's bug sources in typed code (implicit coercion): one way
   of doing things, enforced by the compiler with a precise error and fix-it, even when ported
   code must change. `any` is accepted for TypeScript compatibility and checked at run time,
   like C#'s `dynamic`: a wrong type is a `TypeError` where the value enters typed code, never
   undefined behaviour. Where valid TypeScript depends on a JavaScript behavior everywhere,
   TypeScript compatibility comes first and Velt matches Node exactly: numbers and strings are
   conditions with JavaScript's truthiness (`0`, `NaN` and `""` are falsy, `n || 5` returns an
   operand). No backward compatibility before 1.0.
2. **Performance first.** Rust-level speed and memory, no garbage collector, no pauses. A change
   that regresses a benchmark beyond ±3% doesn't merge; JS-like semantics are paid for only
   where a program actually uses them (e.g. reference counts only for types a program shares).
3. **Safety.** No memory unsafety reachable from ordinary Velt code: a misuse is a compile error
   or a clear runtime error, never undefined behaviour. The debug runtime's checking allocator
   and the goldens enforce it; FFI and native packages get the same bar (signature checks,
   checksums before anything is loaded).
4. **The repository is public.** No secrets, personal data, machine paths or internal process
   wording in code, docs, issues, PR descriptions or commits.

Design decisions and their reasons live in [design/](design/); the language reference says what
is implemented and marks the rest **Planned**.

## Planning

- Work is tracked as **GitHub issues** grouped by milestone. Issues cover the language, the
  standard library and the tooling, not projects built on top of Velt.
- Hand out work in **batches** of related issues that touch the same area, and avoid running two
  batches that restructure the same crates at once (sema, lowering, the runtime and std are the
  usual hot spots; a large cross-cutting change gets the area to itself).
- Design issues get a short design as an issue comment before implementation; the maintainer
  reviews it there.
- Every agent or person works in its **own git worktree** (`velt/main` stays on `main`,
  `velt/branches/<task>` per task) and its own build directory.
- Start every batch with a **fresh agent** and a self-contained prompt (the template below, plus
  where builds and temporary files go on the machine). Send more work to an existing agent only
  for short review fixes on its own pull request: a long-running agent carries its whole history
  into every step, which costs far more than restating the context.
- Work that builds on another open pull request becomes a **stack** (`gh stack`, CONTRIBUTING.md
  "Commits and pull requests"); independent work stays in separate pull requests.

Prompt template for an agent batch:
```
Clone https://github.com/velt-lang/velt (or work in your worktree), create a branch named after
the batch, read CLAUDE.md and CONTRIBUTING.md, then work through issues <list> in order (design
issues: post a short design as a comment first). Keep changes focused on your issues and merge
origin/main often. Run `cargo xtask install-hooks` once (a pre-push hook that runs
`cargo xtask precheck`: fmt, velt fmt, file sizes and clippy on the changed files), and run
scripts/check.sh (the checks your changes need) while iterating and before each pull request;
the merge queue runs the whole gate. Never push with --no-verify to get past a failing precheck. One
pull request per issue or a few related ones ("Closes #N") with tests and docs; a pull request
that builds on another of yours joins it in a stack (gh stack), and so does work past about 1,500
changed lines. Before opening each pull request, run `cargo xtask precheck` and go through the
self-check in CONTRIBUTING.md "Before opening a pull request" (Node comparison for new goldens,
docs, a regression test per fix, no unwrap/expect on user input, benchmark numbers for hot paths,
tests ordered by awaits, not sleeps); post its result as the first comment on the pull request,
not in the description. When a review ends in `Verdict: CHANGES NEEDED`, push fixes for every
required item and say in a comment which commit addresses which item. Follow-ups outside scope
become focused issues. Never stop processes you didn't start.
```

## Reviewing a pull request

Check, in this order, and post the result as a review (`gh pr review <n> --comment --body-file
<file>`, or `--approve` / `--request-changes` on someone else's pull request): a summary, then
numbered required changes with file:line and the fix, then follow-ups that may become issues, and
as the **last line** exactly one of

```
Verdict: APPROVE
Verdict: CHANGES NEEDED
```

That line is what the maintainer loop reads to know where a pull request stands, so write it in
this plain form, with nothing else on the line, and only in reviews; it judges the head the review
was posted on (the status command below also reads it in bold, `**Verdict: APPROVE**`). A pull
request without the author's self-check comment (CONTRIBUTING.md "Before
opening a pull request") gets it as a required change.

1. **Hygiene**: commits authored by the repository's configured author, no `Co-authored-by` or
   tool trailers; the description has no generated footers or session links (it becomes the
   commit message); no internal process wording. The `hygiene` check covers the mechanical part
   (`cargo xtask pr-lint`); review still reads for stale or process wording it can't recognize.
2. **Correctness against the issue and the design**: JavaScript-identical results where the
   program is valid TypeScript (compare with Node); regression tests for every fix.
3. **Soundness and security**: ownership across FFI, use-after-free paths (stale handles must be
   checked registry keys), path traversal, unverified downloads, panics across `extern "C"`.
4. **Performance**: benchmark numbers for anything on a hot path, measured on a quiet machine,
   per platform when the change is platform-specific; nothing outside ±3%.
5. **Contracts**: changes to `ast.rs`, `hir`, `vir.rs` or `docs/internals/contracts/**` are
   deliberate, minimal and documented.
6. **Standards**: CLAUDE.md coding standards (file sizes, docs, no `unwrap` on user input),
   clippy clean on the pinned toolchain, docs updated for user-visible changes.

Large pull requests get a read-only review agent per pull request; a maintainer posts the
review.

**Re-review** after `CHANGES NEEDED`: look only at the commits pushed since the reviewed head
(`git log -p <reviewed>..<head>`; `git range-diff` when the branch was rebased) and at each
required item of the earlier review, not the whole pull request again. When every item is
addressed and the new commits raise nothing new, approve and queue in the same step:

```
gh pr merge <n> --auto
gh pr review <n> --comment --body-file review.md   # ends in "Verdict: APPROVE"
gh pr edit <n> --add-label ci:approved             # starts the pull request's checks
```

The rule stays that nothing is queued before an approving review; queueing with it removes the
wait between approval and the queue. A pull request's checks start only with the label
`ci:approved`; a push starts nothing, so the runners go to the merge queue and approved
changes. After re-reviewing new commits, remove and re-add the label to run the checks on the
new head (until a run passes there, the required `ci` check is missing and auto-merge waits). A new finding in the new commits is a required change like
any other (`Verdict: CHANGES NEEDED`); an older nit that the first review missed is a follow-up,
not a reason for another round.

## Merging

- `main` only changes through pull requests. Required checks: `hygiene` (the title, description and
  commits: `cargo xtask pr-lint`, `.github/workflows/hygiene.yml`) and `ci` (on the pull request,
  the checks its changes need: `cargo xtask check`, rules in `crates/xtask/src/plan.rs`; the label
  `ci:full` selects everything). The **merge queue** runs the whole gate against the pull request
  merged with the latest `main`, then squash-merges: per OS a lint job, the tests and the goldens
  (each built once, then run in parallel shards: `.github/workflows/queue-tests.yml`,
  `TEST_SHARDS` in `crates/xtask/src/queue_checks.rs`; `.github/workflows/queue-goldens.yml`,
  `GOLDEN_SHARDS` in `crates/xtask/src/os.rs`), Linux
  always, Windows when the change touches OS-specific code, and macOS only when it touches code that
  really can differ there (`crates/xtask/src/os.rs`, below). For a change to WebAssembly code the
  Linux build also packs the WebAssembly goldens, which then run in shards of their own
  (`WASM_SHARDS` in `os.rs`) instead of with the other tests. The module is the
  same on every OS, so Windows and macOS run them in the queue only for a change to
  WebAssembly's host side, the tools that build and run the module (`WASM_HOST_PATHS` in `os.rs`:
  the wasm linker and LLVM tool lookups, starting wasmtime, the test harness, the toolchain), and
  only when the queue checks that OS anyway; a merge train (`--full`) runs them on Linux only. On
  Windows and macOS the queue (like a train) checks everything only for a change to an OS layer,
  and the OS-sensitive subset otherwise ("Merge trains" below). The
  nightly runs them on every OS. Enable it with `gh pr merge <n> --auto` in
  the same step as the approving review, never before it.
- The description becomes the commit message. `hygiene` fails on generated footers, trailers,
  session links, machine paths and review-process wording; editing the description re-runs it. It
  does not judge whether the text still describes the head: that stays part of the review.
- Queue a stack bottom-up. When the bottom pull request merges, the next one is retargeted to
  `main` and runs its checks again.
- A nightly workflow runs the whole gate (and the parser's robustness
  test cutting every golden at every character, `VELT_ROBUSTNESS=full`, and the WebAssembly
  goldens, which pull requests and the queue run only for WebAssembly changes, on Linux), the
  checks of the database packages ([velt-lang/db](https://github.com/velt-lang/db) at its main, with PostgreSQL and Redis:
  `db-packages`, which opens, or comments on, the issue "nightly: the database packages fail"; the
  benchmarks here that use them are checked at the commit they pin), the differential
  tests against Node (`tests/difftest`, `tests/httpdiff`), `declare c` checked against C headers (`c-headers`,
  through the pinned zig), std/crypto's constant time under valgrind (`ct-counts`,
  `crates/veltc/tests/ct_counts.rs`; pull requests and the queue run it for a change to
  std/crypto or the check), the Cranelift memory
  stress run (`bench/compile/stress.sh`, `stress.ps1`: long_main_16000 under 2 GB) on Linux and
  Windows, the WebAssembly goldens on Windows and macOS (built once per OS, then run in shards,
  as in the queue), every golden built from std's unit on disk (`golden-units-every`, #2943: one
  build per OS, then four shards that each make the unit, `cargo xtask check --part units`; Linux
  every night, macOS and Windows on Saturdays in debug mode; a program built without the unit for no
  known reason fails, `crates/veltc/tests/golden_units`), the goldens of overrides and classes with
  `VELT_UNITS=1` (`golden-units`); the goldens listed
  `units` in `golden_known_failing.txt`, or `units=<mode>` for that mode, report how they fail and
  fail the leg once they pass; every golden in two more as an installed `velt` builds
  it, on a build cache `velt cache warm --all` filled, each twice; a train builds a sample from
  the unit on every OS; a pull request checks the goldens it adds or edits by units in its
  golden jobs, `crates/xtask/src/check/goldens.rs`), what the functions of a
  third of the goldens asked while they were lowered against the code they got (`asked-goldens`,
  #5249, another third each night: `crates/veltc/tests/asked.rs`), and the `tsc` oracle for
  `velt check --ts-compat` (`crates/velt_tscompat/tests/oracle.rs` against the `typescript`
  pinned in `tests/tscompat-oracle`), a Worker under workerd with its start-up and CPU budgets
  (`crates/veltc/tests/workerd.rs` with `VELT_WORKERD_TIMINGS=1`, the Miniflare pinned in
  `tests/workerd`), and the benchmark guard
  (`bench/nightly.sh`: the instructions each benchmark executes, built with the pinned zig's
  clang and counted with valgrind, against the last run that passed, `compile/check_all_std` per code line of `std/`; more than 3% more
  fails and opens, or comments on, the issue "nightly benchmarks regressed" with the benchmarks
  over the limit and the commits since the baseline; a second table in the job summary marks the
  benchmarks that take longer than their Node version, by wall time, which doesn't fail the
  job), and the build-speed yardstick (`bench/compile/scale/yardstick.py`: `velt check` and
  debug builds of a generated application at 10k and 100k lines, a release build at 10k with
  clang and the linker counted, and its LLVM IR lines at 100k, by instructions per stage, run
  as an installed toolchain with the shipped host of std's JSON generators (but not its prebuilt
  hook objects or std snapshot: std's parse and hook compile stay measured); and that host's
  own build, as a build without a shipped or cached host pays it, at 10k; and `velt check` and
  a debug build at 10k as a second run of a full release layout (prebuilt hooks, std snapshot,
  the build cache on) meets them, for what the caches leave of std's cost per program; and a
  generated user interface (`bench/compile/scale/ui.py`), whose check takes several rounds:
  `velt check`, a debug build again and one after a one-line edit; a
  stage, the functions or statements lowered, the IR lines or the peak memory growing more than
  2.1x per doubling of the lines, or anything past its budget in
  `bench/compile/scale/budgets.tsv` (instructions per line +3%, peak memory +10%, counts of the
  code +1%, not one round of the check more), fails on `main` and opens, or comments on, the issue "nightly build-speed yardstick
  failed"; the budgets are written from the job's `yardstick` artifact with `yardstick.py
  --reuse --write-budgets`; `bench/compile/scale/yard_bisect.py <green> <red> --mode <mode>
  --size <size> --metric <row>` names the commits between two runs that grew a row, measuring
  the halves of the range that grew with one copy of the yardstick); fix failures first ("A red
  nightly" below). A dispatch on a branch
  files no issue for either guard. Pull requests that change velt_syntax, velt_sema, velt_vir,
  velt_opt, velt_codegen_cl or std run a part of it before merge (`pr-yardstick` in ci.yml,
  `bench/compile/scale/yard_gate.py`, #5337): check and debug at 10k lines and the user
  interface after a one-line edit, head against base; a round of the check more than the base
  fails, as do 1% more functions, 10% more memory and a stage more than 3% over the base; more
  than 0.5% warns, the budgets fail as in the nightly, but only warn where the base is over them too (main's excess, the nightly's issue);
  the label `ci:yardstick-accepted`, which only the owner or a maintainer gives,
  accepts a head over the budgets when no stage grew more than 3% (re-run the job after adding
  it); a growth past 3% is the owner's call. `ci:yardstick-100k` adds the debug build at 100k.
  That job, and the merge queue and every merge train on Linux, also run
  `bench/compile/scale/growth.py`: `velt check` at 5k, 15k and 25k lines, where a line added to
  the larger program may not cost more than one added to the smaller (12% over it fails). It has no
  budgets, so nothing accepts a failure: some work is done over the whole program again and again.
  The same job runs the compile-stress build of the nightly on Linux (`bench/compile/stress.sh`:
  16,000 classes under 2 GB of peak memory); Windows' compile-stress and the run-time stress
  suite stay nightly-only (a randomized soak of 20 minutes per OS).
  An intended slowdown is accepted with `gh workflow run nightly -f only=bench -f
  bench_baseline=accept`. Run one part alone with `gh workflow run nightly -f only=stress` (or
  `gate`, `oracle`, `workerd`, `bench`, `yardstick`, `wasm`, `flake`, `cache`, `headers`, `units`, `db`).
- macOS has its own rule (`macos_reason`, `MACOS_PATHS` in `crates/xtask/src/os.rs`), for the queue
  and for the pull request's `lint (macos-latest)`: the runtime, linking and the toolchain, code
  generation, the parts of the standard library that talk to the OS, and the few other files with
  a macOS branch or arm64 code. GitHub often can't supply a macOS runner ("The job was not acquired
  by Runner of type hosted"), which fails a queue entry after 40-50 minutes with no test failing.
  So `velt_loader`, the rest of `veltc`, `xtask`, the lockfile, CI, the scripts and docs run no
  macOS job, even though they select everything else, Windows included; the label `ci:full` still
  does. What this gives up: a break only macOS shows in that other code, or in a change to the macOS
  steps of `.github/actions/setup`, shows up in the scheduled run after the merge, not in the
  queue. Fix it there first, as any red `main`; when a file turns out to differ on macOS, add it
  to the list.
- The queue and the trains lint in one job per OS (`check (<os>) lint`, which also runs the
  doctests, `velt fmt`, std-lint and the smoke test) and run the tests in shards
  (`tests (<os>) / shard <i>/<n>`): one job builds every test binary and packs them
  (`cargo xtask check --part nextest --pack`, nextest's archive), and each shard runs every n-th
  test from it without building. The counts (`TEST_SHARDS` in
  `crates/xtask/src/queue_checks.rs`) make them end about when the golden shards do. On Windows and macOS the unit tests are a job of their own
  (`unit tests`; `UNIT_APART` there), because building them doubles the build. Each test and golden shard runs the goldens and tests the change adds or edits first
  (`VELT_CHANGED_TESTS`, `crates/xtask/src/changed_first.rs`), and stops when one fails.
- A pull request that selects every test of `veltc` (a change to a compiler crate or std) runs its
  tests the same way on Linux: one build, then the shards of `crates/xtask/src/pr_shards.rs`
  (`tests / shard <i>/<n>`), and a `steps` job for the doctests, `velt fmt`, std-lint and the changed
  tests under load. In the one `test` job, which a smaller change keeps, they took 57 to 109
  minutes. A failed shard stops nothing: the author sees every failure.
- `ci.yml`'s scheduled run checks the whole gate on Windows and macOS once a day (without the
  WebAssembly goldens, which the nightly's `wasm-goldens` runs there), and opens or updates the
  issue "main fails on <OS>" when that fails or doesn't finish in its jobs' time limits, with the
  commits since the last run that passed; fix it first. The gate after a push and in the scheduled
  run is parallel jobs per OS (`main (<os>)`, `.github/workflows/main-gate.yml`): test shards, each
  building and running every n-th test (shard 1 also lints and runs the doctests, `velt fmt`,
  std-lint and the smoke test), and the goldens' build and shards (`queue-goldens.yml`, with the
  VIR identity); together they run what `cargo xtask check --full` runs, each step once. A tag
  runs the whole gate before the release publishes (`release.yml`). A push to `main` refreshes the
  build cache: on Linux every time (`main (ubuntu-latest)`), on Windows and macOS with the gate.
  Which OSes the gate runs on is `cargo xtask main-plan`'s (`crates/xtask/src/main_plan.rs`, fed by
  `ci.yml`'s `main-plan` job):
  - a commit a passing run tested runs it only when the change touches the toolchain or the
    dependencies, for the caches (rules in `crates/xtask/src/os.rs`). Tested means a merge queue
    run that passed on the commit (planned from `HEAD^1`, the queue's base), or a merge train's:
    a dispatched run on a `train-*` branch that passed with a head commit whose tree is this
    commit's tree (planned from the train's base, so every PR the train landed counts). A train
    whose PRs land as squash merges onto the base it tested ends on exactly that tree;
  - a commit that is no longer `main`'s tip when the plan runs (the earlier PRs of a train
    landing, seconds apart) skips the gate: the newer commit's run checks the same code. Linux's
    cache and clang's objects still refresh. A commit with the tree of a passed train's earlier
    step waits up to 5 minutes for the next one (`crates/xtask/src/train_steps.rs`), and runs the
    gate if none lands;
  - a commit nothing tested (a direct push, an admin merge outside a train, a train landed onto a
    `main` that moved) runs the gate on every OS, Linux included.

  Pull request and merge queue runs restore the cache but never save their own.
- Clang's objects (`velt-clang-objects-<os>-<arch>-<run id>`, Linux) are a cache of their own. The
  golden shards and the `check` jobs restore the newest entry; a day-old entry makes shards about
  twice as slow as a fresh one, and a `check` job 190-360 s slower. The nightly gate saves one from
  an empty cache, which drops what no program uses any more. A queue entry saves no cache: its
  shards and `check` jobs upload what they added as artifacts (`clang-objects.sh`, kept a day), and
  the push to `main` from that entry (or of a merge train's last PR, from the train's dispatched
  run, which uploads them too) adds them to the newest entry and saves it (the `clang-objects`
  job). That job takes only files named as objects, and only adds them. So what ran in a queue entry
  reaches a cache `main` restores, and the one check is that the queue run passed on the commit that
  landed: a key's content can't be verified without compiling it. The cache is Linux-only, so this
  doesn't reach releases, and the next nightly save, from an empty cache, drops it. So a queue entry
  restores what the last merge compiled, and no job compiles anything to refresh the cache; a push
  whose `main` run was replaced by a later one (only the latest waiting push runs) is the exception,
  and the next one catches up. A build of every golden on `main` would give the same cache without
  artifacts, but costs up to 14 minutes per push. Each landing adds objects, and only a nightly gate
  that passes starts over, so `clang-objects` deletes those compiled longest ago until 3.5 GB stay
  (`clang-objects.sh trim`), about 0.9 GB in the entry; one still in use is compiled and added again
  by the next train. Only the newest entry on `main` stays (`clang-objects` and `cache-prune` delete
  the rest). GitHub evicts what was used least recently once the total passes 10 GB, which can reach
  entries idle for only a few hours, so a key that every job restores stays and one that sits idle
  doesn't.
- Goldens passed by identity (`crates/veltc/tests/golden_skip`): a golden's run is not built and
  run again when its key is one that passed. `velt` takes the key inside the run's own build,
  where code generation would start (`VELT_VIR_KEY_OUT`, `crates/veltc/src/driver/vir_key.rs`):
  the optimized VIR, std's cached and prebuilt objects by their bytes, the code generation
  options, the C libraries, the runtime's kind and the warnings; the test adds the sources of
  everything after that point (backends, linker, runtime, `velt`'s link and run, this test), the
  toolchain's versions, the machine, the environment and the golden's own files. A change to the
  runtime, a backend or the harness runs every golden; a change to std or the front end runs the
  goldens whose code it changed. Goldens in a package, that need a service or that find files by
  the script's path always run. Each golden shard of a queue or merge train run uploads the keys
  of its goldens that passed (`golden-keys-<os>-<n>`); the push to `main` from that run adds them
  to the newest `velt-golden-keys-<sha>` cache entry (`golden-keys` in ci.yml, as `clang-objects`
  does), and pull requests, the queue, trains and the gate after a push restore it
  (`VELT_GOLDEN_PASSED`); the scheduled gate doesn't, so every golden runs once a day. The summary
  lists each golden passed by identity. A key holds what a run builds, links and runs with, so an
  older key stays true; a missing or stale entry only runs more. The front end runs either way
  (the key is its output): what this saves is code generation, the link and the run, about half
  of a golden's time from a cold build cache, as CI's shards start.
- The VIR identity (`veltc::eager_std_identity`, each golden built twice, with std loaded up front
  and on demand) compares a fixed sample everywhere but the nightly: one golden in 8, chosen by a
  hash of the golden's path, so a new golden moves no other in or out and every machine picks the
  same ones. It is part of the gate's `golden` part, beside the goldens, because the golden jobs
  and shards finish long before the test jobs (after the unit tests it would make the `check` jobs
  20 to 41 minutes longer). The queue and merge trains (each golden shard its share), the
  `main (windows/macos)` job after merging and a local `cargo xtask check` run the sample when the
  change can reach the comparison, and nothing otherwise (`Plan::vir_identity_queue`,
  `VELT_VIR_IDENTITY`). A pull request's `golden` job (Linux) runs the sample too, except for a
  change to the code loading std on demand (`VIR_IDENTITY_CODE` in
  `crates/xtask/src/plan_rules.rs`), which its own plan knows: then every golden
  (`Plan::vir_identity_pr`). The same binary's site_vars test (each program with and without
  error-set variables) compares every program before merge for a change to velt_sema's
  `throws/`, the test or its programs (`pr-site-vars` in ci.yml, 4 shards of about 16
  minutes; the paths in pr-plan's step `site_vars`): a change there broke programs outside
  the sample on 12-15 to 12-17 (#5337). A pull request that selects every golden runs them in the queue's
  Linux shards instead of the one `golden` job (`pr-golden`, crates/xtask/src/pr_shards.rs:
  goldens, WebAssembly goldens and the whole comparison together ran past the job's 210 minutes,
  #4672), the comparison of every golden in five shards of its own (`--part identity`). The queue's `--full` plan knows no changes, and until 2026-11-23 it ran
  all of it whenever that code changed anywhere in the train, which a train of ten pull requests
  nearly always did; that took the Windows golden shards to their 55-minute limit. The nightly gate
  on Linux compares every golden (`VELT_VIR_IDENTITY=all`): what it checks, the order std loads in,
  doesn't depend on the OS. Locally, `cargo xtask affected` suggests every golden for such a change:
  `VELT_VIR_IDENTITY=all cargo xtask check --part golden`. What the sample misses shows up in the
  next nightly.
- A check the selection missed shows up in the merge queue; tighten the rule in
  `crates/xtask/src/plan.rs` (with a test in `plan_tests.rs`) rather than adding `ci:full`
  habitually.

### Merge trains

When runners are scarce (a few concurrent jobs, macOS the tightest), the queue's one-run-per-PR
crawls. A maintainer can instead land approved pull requests in **trains**: several approved PRs
merged together onto `main`, one gate run (`ci` by `workflow_dispatch` on the `train-*` branch),
then each PR squash-merged in order. The run checks everything on Linux. On Windows and macOS it
checks everything only when the train's changes since its base touch an **OS layer**, and
otherwise the **OS-sensitive subset** (owner, 2026-12-07: a train waited hours for the five macOS
runners). Both are data in `crates/xtask/src/os_subset.rs`, with their tests:

- OS layers (`OS_LAYERS`, `os_layer_reason`): code generation (`velt_codegen_cl`,
  `velt_codegen_llvm`), `velt_support`, `velt_link`, `velt_toolchain`,
  build scripts, `rust-toolchain.toml`, `.cargo/`, `Cargo.lock`, `.github/`,
  `scripts/`, `crates/xtask/`, the parts of std that talk to the OS (`std/fs`, `net`, `os`,
  `process`, `host`, `native`, `ffi`, `task`, `time`, `arch/arm`, `prelude/timers.velt`),
  `std/imports.velt` and every std file it names under a `win32`, `darwin`, `arm64` or `native`
  key, every std file that declares C functions (`std_os_files`, read from the files when the
  crate graph loads), `velt`'s linking and driver layer (`link.rs`, `commands/build.rs`,
  `driver/memory.rs`, `driver/std_cache/`, `native/`), `velt_loader`'s `import_meta.rs`, any file
  with an OS in its name (`_win32`, `_darwin`, `_unix`, …), the files `MACOS_PATHS` lists in
  `os.rs`, and WebAssembly's host tools. Documentation never counts.
- The subset (`Plan::os_subset`, `VELT_OS_SCOPE=subset` with `--full`): lint as everywhere, the
  tests of the OS crates (`OS_CRATES`), `veltc`'s unit tests and its integration tests for the
  scheduler and threads, std's tests, files, processes, standard input and output, sockets, C,
  linking and the prebuilt objects, unwinding, the CPU, clocks, packages, the example apps and the
  VIR/IR shape checks (`VELTC_TESTS`, `VELTC_TEST_SUFFIXES`), the smoke test, and about a sixth of
  the goldens: the families in `GOLDEN_FAMILIES` plus every golden that imports an OS module of std
  (`OS_MODULES`), declares C functions or has a `// requires:` line. The goldens and tests the
  train adds or edits join it (`os_extra`, `changed_tests`: a golden by any of its files, a test
  of `veltc` by its file or directory, another crate's tests, std's `velt test` files, and the
  goldens on the lines of `golden_known_failing.txt` it adds or removes); more than 150 of them
  check everything instead. Its golden shards are
  `SUBSET_GOLDEN_SHARDS` (2 on Windows, 1 on macOS); the list goes to the golden test as a file
  (`VELT_GOLDEN_FILE`), too long for an environment variable on Windows.

`queue-plan` prints which one and why (`os_scope`, `os_scope_reason`), and `cargo xtask affected
--full --base <train base>` says the same locally. About half the trains (37 of 76 in the 150
commits before 2026-12-07) touch no OS layer; most that do touch `velt_rt` or code generation, so
building those PRs into trains of their own keeps the others on the subset. A break that only
Windows or macOS shows outside the subset is found by `ci.yml`'s scheduled run the next morning:
its issue "main fails on <OS>" names the failing tests and lists the commits merged since the last
scheduled run that passed on that OS, which is where to bisect. The scripts are in
`.claude/scripts/`:

- `train.sh <pr> <pr> …` builds `train-<mmdd-hhmm>` from `main` plus each PR's current head,
  pushes it and starts the full run. It refuses a draft or a conflicting PR, and a PR whose head
  has no passing `ci` check of its own (label it `ci:approved` at approval and wait for the run):
  on 2026-12-07 five trains failed on breaks that the PRs' own checks select (lang goldens,
  velt_rt's documented ABI test), because none of those PRs had run them. `--no-pr-ci` skips
  that check, for emergencies only. Before it pushes, the merged tree must pass
  `scripts/tree-check.sh`: what PRs that pass alone can break together, which `queue-plan` checks
  again in the run's first minute. That is the size of every Rust file (50 lines over the limit
  are allowed here, and named), and a `FORMAT` number (the version of what a cache keeps) that two
  PRs raised to the same value. Its record (branch,
  base, each PR's head, the run id) goes in `$VELT_TRAINS_DIR` (default `~/.velt-trains`). Set
  `VELT_TRAIN_SSH` to build the merge on another machine where checking out the tree is slow.
- `train-land.sh <train>` lands a green train: it squash-merges the PRs in order (admin: the full
  gate passed on exactly this tree) and deletes the branch. It skips a PR whose head changed since
  the train or that was closed, and stops at a merge conflict. `main` may have moved since the
  base only on files the train doesn't touch (trains on disjoint files run side by side).
- `trains.sh <run>:<train> …` watches several trains as a Monitor: one status call per train
  every 5 minutes; green → `train-land.sh`; failed → rerun the failed jobs once; failed again →
  report. It exits after 29 minutes (a Monitor's expiry doesn't kill it), so re-arm it.
- `whyfail.sh <run>` prints each failed or cancelled job's failing step and FAIL/error lines,
  including the real failure behind a fail-fast cancellation.

Rules: only approved PRs with a passing `ci` on their head; never push to a branch that is in a train (its head would change and
the PR is skipped at landing); after a failure, rebuild the train without the failing PR rather
than waiting on it. Fewer, bigger trains use fewer runners than many small ones.

Before a train of changes to the checker is built, `bench/sigx_page/check.sh` runs on its last commit
(5 to 10 minutes with a debug compiler): `page`, `idle` and `core` are `ok`. It checks real sources that
aren't in this repository, so no pull request's checks run it, and it has found what every test here
passed (a page refused after 68 rounds of the check instead of 16).

## Keeping the machinery healthy

- **Toolchain**: Rust is pinned in `rust-toolchain.toml`. Upgrade it in its own pull request
  (new versions bring new lints; clippy runs with `-D warnings`).
- **Flaky tests are bugs**: fix the cause instead of re-running. No wall-clock limits: a cost test
  counts the work (polls, buffer growths, bytes sent) or measures CPU time (a process's in
  `crates/velt_sema/tests/common/process_work.rs`, compared between interleaved sizes; a thread's or
  a child process's against a generous bound), and a speed check belongs in `bench/`. Tests and
  goldens order events by awaits, channels or observed state, not by sleeps; a wait loop's deadline
  is a hang guard (a minute), not an assertion. Pull requests repeat their changed test files under
  load (`cargo xtask repeat`, on Linux and Windows) and lint tests for fixed waits (`// timing:
  <reason>` marks a test of time; CONTRIBUTING.md "Testing"); the nightly `flake` job repeats the
  async goldens, the reload goldens and the packages' tests on Windows and macOS. Tests that build
  executables must not reuse a path a crashed process may still lock.
- **A red nightly** gets an answer the same day, so red doesn't become the normal state:
  - The bench guard holds its baseline until a run passes, so every later run fails again and
    the commit range in the issue grows. Measure before deciding: count the regressed
    benchmark's instructions at the range's ends and bisect it, with cachegrind as
    `bench/nightly.sh` does (`bench/compile/count_check.sh WORKDIR REF...` for
    `compile/check_all_std`, `bench/compare_refs.sh` for the programs; Linux only, so on macOS
    in a Linux container, where the count doesn't depend on load).
  - A commit that slows the compiler or a program without need gets a fix with a regression
    test. Growth that is the point of the change (a type-checking feature that costs work on
    every line, a slower but correct runtime path) is accepted with `gh workflow run nightly -f
    only=bench -f bench_baseline=accept`; say on the issue which commits it was and why, then
    close it. More of `std/` to check is not a regression: `compile/check_all_std` is compared
    per code line of `std/` (blank and comment lines don't count, so added documentation can't
    hide a slowdown); `bench/compile/all_std.velt` imports every std module and the row runs it
    with `VELT_CHECK_ALL_STD=1`, so that all those lines are checked (a test in
    `crates/veltc/tests/bench_programs.rs` names a missing one).
    The bench job runs on a fixed runner image: the counts depend on its C library and valgrind,
    so a new image is a pull request of its own, followed by accepting the new counts.
  - "nightly benchmark guard failed to run" means nothing was compared: a benchmark did not build
    or did not run with no arguments (the last name in the log of the `bench/nightly.sh` step).
    Fix that; it is no regression, and the next run measures everything.
  - Any other job: find the commit (`gh run view <id> --log-failed`), fix it with a regression
    test or open an issue that says why it waits.
- **Platform gaps** found by CI (e.g. a test that is skipped on one OS) get an issue, and any CI
  workaround references it and is removed with the fix.
- **Disk**: builds are large. On small system disks put `CARGO_TARGET_DIR`, `VELT_GOLDEN_WORK`
  (and ideally `TMP`, `RUSTUP_HOME`, `CARGO_HOME`) on a bigger disk, and remove worktrees and
  their build directories when a pull request has merged. In WSL, build only under the mounted
  bigger disk (`/mnt/d/...`, `TMPDIR` too): the WSL home directory lives in a disk image on the
  system drive that grows and never shrinks on its own.

## The maintainer loop

Most of the time a pull request spends open is spent waiting for a review or a re-review, not
being fixed. So a maintainer session (`/maintain` in Claude Code, `.claude/commands/maintain.md`)
works in this order, finishing each step before the next:

1. **What is red** on `main`, in the merge queue or in the nightly workflow (`gh run list
   --branch main --workflow ci`, `gh run list --workflow nightly`, the issues "main fails on
   <OS>" and "nightly benchmarks regressed"): fix it or hand it out first.
2. **Re-reviews**: pull requests whose last verdict is `CHANGES NEEDED` and that have new commits
   since (above). They approve and queue in one step when everything is addressed.
3. **Unreviewed pull requests, smallest first**: small ones merge fastest and unblock stacks.
4. **Issues and batches**: `gh issue list --milestone …`; check running batches, hand out the
   next ones.
5. **Housekeeping**: prune merged branches, stale worktrees and their build directories.

Where each open pull request stands, smallest first (size, last verdict, and whether commits
arrived after it):

```
gh pr list --repo velt-lang/velt -L 100 \
  --json number,additions,deletions,headRefOid,isDraft,reviews --jq '.[]
  | select(.isDraft | not)
  | ([.reviews[] | select(.body | test("(?m)^\\**Verdict: "))] | last) as $r
  | [.number, .additions + .deletions,
     (($r.body // "") | capture("(?m)^\\**Verdict: (?<v>APPROVE|CHANGES NEEDED)").v // "unreviewed"),
     (if $r == null then "-" elif $r.commit.oid == .headRefOid then "head reviewed"
      else "new commits" end)]
  | @tsv' | sort -t$'\t' -k2 -n
```

`CHANGES NEEDED` with `new commits` is step 2; `unreviewed` is step 3; `APPROVE` with `new
commits` (a rebase, or a fix pushed after approval) gets a quick look at the new commits and is
queued again if the queue dropped it.

**Run it on a schedule** while batches are running, instead of only when someone starts it:
`/loop 30m /maintain` in Claude Code (every 30–60 minutes), or a scheduled agent with the same
prompt. Each run reports only what changed since the previous one. Stop the loop when no batch is
running and nothing is open.

### Watching for events

A loop every 30 minutes still leaves a reply waiting up to half an hour.
`.claude/scripts/pr-watch.sh` prints a line when
something happens: `NEW PR`, `PUSH`, `READY` (out of draft), `COMMENT`, `MERGED`, `QUEUE FAIL`.
Run it as a Monitor in Claude Code (it ends after 29 minutes; start it again each time) and act on
each line:

- `NEW PR`: start a review (smallest first when several arrive).
- `PUSH` then `COMMENT` from the author on a pull request at `CHANGES NEEDED`: the re-review is
  due now. Check who wrote each comment: a comment from the author, not only a push, can answer a
  review (a description-only change, or a question).
- `QUEUE FAIL`: triage it (below) before anything else.
- `MERGED`: queue the next pull request of a stack; remove the merged branch's worktree and build
  directory once its agent has finished.

### Reviewers and authors that keep their context

A review agent that reviewed a pull request is resumed for each later round of it (in Claude Code,
`SendMessage` to the same agent), not replaced by a new one: it still knows the code, its probes
and what it asked for, so a re-review of the required items takes minutes, not a fresh review's
hours. The same holds for the agent that wrote the pull request when it gets a review to fix.
Brief a re-review with what changed (the head, the author's reply) and a time box.

### What a review requires

A required change is one of: wrong output (against Node and `tsc --strict`), a crash or an `ICE`
on user input, unsoundness (memory, types, concurrency), a slowdown over 3% (the "±3%" rule
above), or a missing or ineffective test for the change (a test that passes with the code broken
on purpose counts as missing). Everything else (a pre-existing gap the review found, a design
alternative, an older nit) is a follow-up: the review lists it, and the maintainer files it as an
issue in the same step, so it neither blocks the pull request nor gets lost.

When a decision is the maintainer's to make (accept a documented difference, a partial fix with
the rest in an issue, which of two designs), decide with the recommendation, say on the pull
request or issue what was decided and why, and continue. Ask the owner only for what changes the
language or the project's direction.

### Triaging a merge queue failure

The queue runs with fail-fast, and each entry is tested merged with the entries ahead of it, so
one failure can cancel and fail the runs behind it. For each `QUEUE FAIL`:

1. Find the job that failed first: its annotation says "failed (see its failed step); cancelling
   the rest of the run"; the other failed jobs are cancellations. The fail-fast action cancels
   the failed job too, so every job of the run shows as cancelled and the entry as UNMERGEABLE:
   that is a failure, not a spurious drop. The `requeue` workflow comments on the pull request
   with the failed job, its step and the first failure lines of its log; a run with no failed
   step and no time limit was cancelled by the queue because an entry ahead of it dropped.
   Never queue a pull request again unchanged after a failed step: it fails again and restarts
   every entry behind it. Only a flaky test (below, with its issue) or
   GitHub's infrastructure (the `requeue` workflow) justifies queueing the same commit again.
2. Read its log (`gh run view <run> --job <job> --log`) and decide which pull request caused it:
   - **This pull request** (a test, the file-size rule, a conflict with what merged meanwhile):
     its author fixes it on the branch (merge `main`; split a file with headroom, not to exactly
     800 lines), and queues it again once CI is green. A mechanical fix needs no new review.
   - **A pull request ahead of it in the queue** (the failure is in code this one doesn't touch):
     take the culprit out of the queue so it stops failing the others, and leave the rest queued.
     A branch can't be pushed while it is queued, so dequeue it before its author pushes
     (the id from `gh pr view <n> --json id`):

     ```
     gh api graphql -f query='mutation { dequeuePullRequest(input: {id: "<id>"})
       { clientMutationId } }'
     ```
   - **A flaky test** (passes on its own, fails under load or timing): open an issue for the
     cause ("Flaky tests are bugs" above) and queue the innocent pull request again; the fix is
     the issue's, not a reason to hold the pull request.
3. A failure that a run created before the culprit was dequeued can still arrive afterwards;
   check the queue (`gh api graphql` on `mergeQueue`) before acting on it twice.

A run that failed for GitHub's infrastructure only (a job no hosted runner picked up: "The job
was not acquired by Runner of type hosted even after multiple attempts", or an internal error of
GitHub Actions, and no other failure) needs no triage: the `requeue` workflow
(.github/workflows/requeue.yml) puts the pull request back into the queue, at most twice per head
commit, and comments on it. Re-queue by hand only when it says it gave up or could not enqueue.
For any other failed run it comments what failed (`requeue.py explain`, tested on the saved runs
and logs in scripts/requeue/fixtures).
`python3 -I scripts/requeue/requeue.py <run id>` prints its decision for any run; a new
infrastructure signature goes into `INFRASTRUCTURE` there with a saved run in
scripts/requeue/fixtures and a case in crates/xtask/src/requeue_tests.rs.
