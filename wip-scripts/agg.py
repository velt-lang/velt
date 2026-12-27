# agg.py <run.txt>...: the stages of warm.py's runs: wall span and CPU of each
import re, sys
for f in sys.argv[1:]:
    rows = []
    for l in open(f):
        m = re.match(r"\s*([\d.]+)\s+([\d.]+)s cpu\s+([\d.]+) ppid (\d+) pid (\d+) (.*)", l)
        if m: rows.append((float(m[1]), float(m[2]), float(m[3]), int(m[4]), int(m[5]), m[6]))
        elif l.startswith(("==", "velt:")): print(l.strip())
    top = rows[0][4]
    st = {}
    for a, w, c, pp, p, cmd in rows[1:]:
        if pp != top: continue
        k = "unit check" if "warm-" in cmd and " check " in cmd else "hooks clang -c" if "clang" in cmd and " -c " in cmd else "servers native" if "--cpu native" in cmd else "servers default" if "server/src" in cmd else "hot programs" if " build " in cmd else "other"
        s = st.setdefault(k, [a, a + w, 0, 0, 0]); s[0] = min(s[0], a); s[1] = max(s[1], a + w); s[2] += c; s[3] += 1; s[4] += w
    for k, s in st.items(): print(f"   {k:16} {s[0]:6.2f} to {s[1]:6.2f} wall {s[1]-s[0]:6.2f} cpu(self) {s[2]:6.1f} n {s[3]} summed wall {s[4]:.1f}")
    print(f"   velt itself incl. waited children cpu {rows[0][2]}")
