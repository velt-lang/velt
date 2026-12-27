# BRIEF: first builds of servers with nothing of packages/ in the toolchain (#7066, T-1173)
Written by cloud-0c3dfc05, 27 December, for a fresh session that knows nothing. Read `crew memory velt/crew` first. PROVED = measured or tested; READ = from the code; RECKONED = arithmetic only.

THE OWNER'S RULE, his words (17:12Z): "remember that things in packages folder such as http server should be treated as external package they will move and not ship with standard".

GOAL: rows (b) and (c) of http_hello, regex-server and todo-api at or under 0.6.0, by the clock and in instructions, with http-server an ordinary dependency, nothing of it named in the compiler or shipped. (b) = the first debug build in a home warmed by `velt cache warm`; (c) = the same after one build of another server in that home.
TODAY (PROVED, ms, 0.6.0 | std-only warm-up): (b) http_hello 556 | 661, regex-server 573 | 820, todo-api 598 | 715.

THREE PARTS and what each is worth:
1. THE UNIT, about 100 ms (PROVED by stages: sema 283 against 183). The made-up program's unit isn't found. The message: "no unit on disk with the program's packages: checked over std's unit", velt_sema/src/whole_check.rs:223. The reason (READ): velt_sema/src/units/disk.rs `packages_key` hashes every module of the packages THE CHECK LOADED, so a made-up program that also imports `http-server/websocket` has another key than a server that doesn't. The second background step of 1.8 s is this unit being made (veltc driver/units_background.rs `make_packages`, `velt cache make-packages-unit --program <file>`; "making the unit in the background").
   Ways to look at: a unit per set of modules that an entry of the package loads; or a key by module, so a unit with more of the package serves a program that uses less.
2. THE FUNCTIONS, by a program the compiler makes up from the package's exported functions as values AND the variants they name with @variant: 92 to 95 % of a server's functions found (PROVED, with roots2.velt written by hand; the compiler doesn't make one yet). At most 64 roots, with a message when that bites (decided).
3. THE START of the lowering, 30 to 45 ms for http_hello and todo-api, 130 to 150 for regex-server (PROVED as a start made from the hand-written servers, not yet from a made-up program).
TOGETHER, RECKONED: about 460 / 520 / 510 ms in (b).

ORDER (s816): 1, 2, 3, then ALL THREE TOGETHER measured before anything is polished. Then the pull requests in an order in which main never gets slower in between; 'no packages in the toolchain' among the last. Readers: cloud-90c51260; for the unit andii-alien01-s734. cloud-31854337 (claude/any-fixed-package: any package with fixed contents in the unit, by content; it also removes the checksum of http-server) knows the unit and answers, but is busy.
TO TEST: packages both ways, in the unit and with the program (velt/db's three, sigx's, ours); 'install, then build at once'; two builds at the same time; $CI set; a package changed or removed after warming; a full disk. Cache size 44 MB against 16: look at it, no blocker.
OPEN POINTS of cloud-90c51260's reading of the start: A (record_shaped only where all programs have it), C (ordinary builds after an edit are as before) and the small ones are DONE. B: after the first edit log-server, todo-api and chat-server are byte for byte the program a build from nothing gives (PROVED); http_hello and regex-server keep u64[] and usize[] counted, about 600 bytes, no instructions: accepted by s734, to be said in the pull request. My draft of that text is below.

DECIDED (s816, s734): warming by what the user installs. The compiler makes a program up from a package's exported functions AND the variants they name (@variant), builds it in the background after `velt install/add/update` (and after a build that met a package not warmed yet), into the user's cache, by content and version, never by name. No new key in package.velt. Number 5 of s734's list (any fixed package in std's unit) and the checksum: cloud-31854337, branch claude/any-fixed-package. #7661: s828.
NEVER: make the user wait, hold a lock a build waits for, run in CI ($CI) or with VELT_CACHE_WARM=off, run a package's code, generators or native build, fail loudly.

MEASURED (tables: branch claude/first-build-rows-wip, bench/first-build/lists/summary-1227.txt and the logs beside it):
- functions: made-up program with variants finds 92 to 95 % of a server's functions, as the hand-written servers did. Exports as values alone: 82 to 85 % but none of the big ones (connection is made for H = NoHttp2 in ordinary servers, SpeaksH2 through the value; not for the handler's error type).
- the start (my branch): 30 to 150 ms.
- (d) an edit with the package outside the unit: 5 to 12 % over 0.6.0. Don't take that out.
- correction: serve and serveHttp have 4 @variant lines each, 3 different variants.

BRANCHES, on main 59a6835db6:
1. claude/first-build-lowers-once. The start of a first build: velt_vir lower/boxing/seed/starter.rs (what several programs share), veltc driver/last_counted.rs (kinds `counted`, `counted-start`; leave_starter; VELT_COUNTED_START=<package>|off), passes.rs (borrowed_start). Tests: starter.rs, tests/counted_borrowed.rs, veltc tests/first_build_start.rs. The last test there (a_servers_first_build_lowers_it_once_and_leaves_two_types_too_many) HAS NOT RUN YET. Not run either: the whole of `cargo test -p veltc`, precheck, check.sh, identity tests. To change: warm.rs calls leave_starter with "http-server"; the background build of a package has to call it instead, from the entry the made-up program leaves (and from the user's own first build). A start from ONE program takes no object types (starter.rs `using.len() > 1`): http-server's options are one, needed for one pass, so look at that first.
   Reader's points (cloud-90c51260) are in. After an edit u64[] and usize[] stay counted in http_hello and regex-server (+600 bytes, no instructions): accepted by s734.
   Found bad and left out: lowering again a function that asked too early (late_answers/traces.rs): a table made while it asks isn't made again, which can hide a missing trace, a leak.
2. claude/no-packages-in-toolchain. Warm-up programs of std alone (share/velt/warm/users), package.sh / package.ps1 without http-server. NEVER BUILT: only the programs were checked, server.velt also run, with another compiler. scripts/smoke-clean.sh not looked at. Must not land alone.
3. claude/first-build-rows-wip: scripts. README in bench/first-build. They expect /home/user/b9 (bench.py, layout2.py of bench/rows-join; 0.6.0's archive in r060, a layout per side in pk, a tree per side in T).

TRAPS
- A home for timing: copy a warmed one per build, and delete the output with its stamp: an unchanged program is skipped by the stamp and leaves no entry (made one of my rows void).
- Killing a timing script in the middle leaves T/<side> renamed to prog.
- `cargo test -p veltc` builds velt with other features than `--workspace`, and any rebuild empties the warmed cache.
- Compare what a program lowers with `velt build --emit=vir` and cmp.py / share.py, by lines, not by number of functions.
KNOWN ROWS OVER 0.6.0 that are not this work: regex-server in an empty home +7 %, small programs with regular expressions, a server that calls fetch +3 to +5 %.

DRAFT of the start's pull request (written when it was made from `velt cache warm`'s servers; who makes it changes):

Part of #7066

The first debug build of a server lowered it two or three times: every pass but the last finds which types need a reference count, and most of those are std's and the server package's, the same in every server. It now starts from what the servers of `velt cache warm` count, and lowers most servers once.

## What changed

- **`velt cache warm` leaves a start for the server package** in the build cache (kind `counted-start`), made from the counted types its servers end with (`velt_vir` `lower/boxing/seed/starter.rs`, `veltc` `driver/last_counted.rs`). Its key holds the compiler, the target, std and the package's name.
- **The first build of a program that uses the package starts from it.** A program without the package never looks for one, so small programs build as before. So does a program that uses modules of the package the warm-up's servers don't share (a WebSocket server): such a start would lack too much.
- **A start names nothing of the programs it comes from**: a type is taken when it is built in, std's or the package's; an object type, the program-wide flags and the names std asks for only where all of them have it. Locks, proxies, weak references, left out `await` steps and what a program asked for are never in it.
- **The next build starts from what the program itself asks for** (`Cx::needed`), so what a start has too much isn't carried on. In two of the five servers compared, two array types of numbers stay counted.
- The warm-up's `http.velt` lets an error through to the server and uses a match, as many servers do, and the servers are built once more from the start, so that the functions they leave in the cache are the ones a first build looks for.
- Within a pass that began from such a start, a type that is only borrowed inside a counted object costs no second pass, and a pass that turns out not to be the last builds no more bodies. Builds from nothing and after an edit are as before.

## When a start doesn't fit

What it lacks, the pass finds when it closes, which compares everything, and another pass follows. What it has too much is counted without need: size, never behaviour. Where it would change behaviour (a lock's `read` made exclusive) or lowering refuses, it is thrown away and the program is lowered from nothing. A start that is missing, cut off or damaged is none. `a_start_that_does_not_fit_changes_only_what_is_counted` builds six programs from all that seven others count: the locks, the functions and the build after it are those of a build from nothing. With the check for locks taken out, or with the surplus carried on, it fails.

`--release` builds never use one. `VELT_COUNTED_START=<package>` has every build start from that package's, `off` has every build start from nothing; both are for comparing.

ADDED 27 December, after s734's question (PROVED, 3 builds each, main 3bdd0410ff): PART 1 IS SOLVED BY LEAVING OUT THE SECOND ENTRY. The made-up program with only the package's MAIN entry imported (bench/first-build/roots3.velt: roots2 without `http-server/websocket`) leaves a unit that http_hello, regex-server and todo-api all find. So: one made-up program and one unit per entry of a package. sema 283 -> 181 ms (http_hello), 308 -> 212 (regex-server), todo-api 210. The build's own total in (b), std-only programs and roots3 in the warm-up, WITHOUT the start: http_hello 457, regex-server 625, todo-api 532 ms (`--timings`; the clock from outside reads about 25 ms more), against 0.6.0's 556 / 573 / 598 by the clock. So http_hello and todo-api are under 0.6.0 with parts 1 and 2 alone; regex-server still needs part 3 (its lowering is 257 ms in three passes). NOT tried: a server that imports both entries (chat-server): which unit does it find?
