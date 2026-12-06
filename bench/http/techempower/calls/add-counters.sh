#!/bin/bash
# Local-only call counters for the /json syscall count (#4522): recv with data, recv that found
# nothing, tryRead answered by the readiness gate (#4556 only), send calls, sends that took less,
# and recv/send made on a thread whose I/O block isn't the source's reactor. Printed on the
# VELT_SCHED_DEBUG line. Usage: add-counters.sh <tree>
set -e
T=$1
cd "$T"
m=std/lang/hooks/sched_mem.velt
perl -0pi -e 's/(export const SPIN_YIELDS = new Atomic<usize>\(0\);\n)/$1export const C_RDATA = new Atomic<usize>(0);\nexport const C_REMPTY = new Atomic<usize>(0);\nexport const C_RGATE = new Atomic<usize>(0);\nexport const C_SEND = new Atomic<usize>(0);\nexport const C_SPART = new Atomic<usize>(0);\nexport const C_ROFF = new Atomic<usize>(0);\nexport const C_SOFF = new Atomic<usize>(0);\n/' "$m"
f=std/net/fd_io.velt
# recv results
perl -0pi -e 's/(      n = pipe \? read\$net\(fd, m\.ptr\(p\), len\) : recv\$net\(fd, m\.ptr\(p\), len, 0\);\n    \}\n)/$1    if (n > 0) { m.C_RDATA.add(1, "relaxed"); } else if (n < 0) { m.C_REMPTY.add(1, "relaxed"); }\n    if (io.io() !== m.ld(s + io.S_IOB)) { m.C_ROFF.add(1, "relaxed"); }\n/' "$f"
# gate (present only with #4556)
perl -0pi -e 's/(  if \(!wt\.satisfied\(s, io\.K_READ, 0\)\) \{\n)/$1    m.C_RGATE.add(1, "relaxed");\n/' "$f"
w=std/lang/hooks/sched_io_write.velt
perl -0pi -e 's/(    const k = unsafe \{ send\$io\(m\.ld\(s \+ io\.S_FD\) as i32, m\.ptr\(p\), n, r\.SEND_FLAGS\) \};\n)/$1    m.C_SEND.add(1, "relaxed");\n    if (k >= 0 \&\& (k as usize) < n) { m.C_SPART.add(1, "relaxed"); }\n    if (io.io() !== m.ld(s + io.S_IOB)) { m.C_SOFF.add(1, "relaxed"); }\n/' "$w"
d=std/lang/hooks/sched_debug.velt
perl -0pi -e 's/(pollsReopened=\$\{m\.POLLS_REOPENED\.load\(\)\})/$1 rdata=\${m.C_RDATA.load()} rempty=\${m.C_REMPTY.load()} rgate=\${m.C_RGATE.load()} send=\${m.C_SEND.load()} spart=\${m.C_SPART.load()} roff=\${m.C_ROFF.load()} soff=\${m.C_SOFF.load()}/' "$d"
grep -c "C_" "$m" "$f" "$w" "$d"
