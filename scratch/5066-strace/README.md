# #5066 item 2: system calls by kind of thread (strace, needs root)

Not for merging. For a Linux x86_64 machine with root, Node 23.6 or newer (or 22 with
`--experimental-strip-types`), pnpm 10 and strace.

1. Elmhood: `gh repo clone andtii/elmhood && git -C elmhood checkout 2de7e31e && (cd elmhood && npx -y pnpm@10.28.2 install --frozen-lockfile)`.
2. The 0.6.0 server: download `velt-0.6.0-x86_64-unknown-linux-gnu.tar.gz` from velt's v0.6.0 release, then
   `cd elmhood/server && <toolchain>/bin/velt build --release -o ~/server-060`.
3. The main server: copy `elmhood/server` to `elmhood/server-main` (inside the checkout: it imports
   `../../packages`), point `package.velt`'s `http-server` at `{ path: "<velt checkout>/packages/http-server" }`,
   delete `velt.lock.json`, and `VELT_STD=<velt checkout>/std <velt checkout>/target/release/velt build --release
   -o ~/server-main` with velt's release runtime built (`cargo build --release -p veltc --bin velt -p velt_support`).
   The `clock` package's C declarations are checked with zig 0.17.1: if velt can't fetch it, set `VELT_ZIG`.
4. For each server, twice, alternating: `sudo bash strace5066.sh <elmhood> ~/server-<v> <v>-<n>`.
   Each run takes about 1.5 minutes and prints its counts (`out-<label>/summary.txt`).
5. Send the summaries, and `nproc`, `uname -r`, `strace -V`.
