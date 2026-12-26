# State, 2026-12-26 23:30Z

- `claude/zeros-where-read` db78c0bf44 on main dd7e513766: a local is zeroed on entry only where a path reads it unassigned. velt_opt's tests and precheck pass; small programs and the page measured (none dearer). Running: 420 goldens in release LLVM, a share of the wasm goldens. Next: pull request (text ready), self-check as its first comment; batch 15 or 16.
- `claude/zeros-where-needed` 6d82388c1c: the same commit and a second one (Cranelift: the result's address out of the loops' registers) on the errors change; approved. The second one is not for main (nothing gets dearer there without it).
- `claude/trial-errors-poll-frames` 3326c720c1: 6d82388c1c + poll-frames 2a36af5fe2. Compilers built; the page's counts running for main f1f8474af2, that + poll-frames, 6d82388c1c, both.
- `claude/http2-on-request` c36ffaf919 on main dd7e513766: written and approved in its first form, rebased cleanly. Left: the http-server package's tests, `std_scheduler_tls`, `std_scheduler_fair`, precheck, pull request, docs-sync issue, release-note line. (http2 is on by default with tls, off without, the same for serve(); 400 and one line on stderr as a hint; no http3.)
- `claude/any-prototype-once` (WIP): Object.getPrototypeOf of an `any` through one helper; golden and test written, no pull request yet.
- `claude/proxy-set-by-glue-2` c59c3a4b86: joins the errors change only if it does so cleanly; not measured on it.
- Follow-ups filed: #7661 (results in registers), #7698 (an error's way out in glue made per type), #7697 (folding on Linux).
