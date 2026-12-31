"""How often each function was called, per unit. usage: calls.py <callgrind.out> <units> [min]"""
import re, sys, collections
names, calls, cost = {}, collections.Counter(), collections.Counter()
def name(t):
    m = re.match(r"\((\d+)\)(?: (.*))?", t)
    if m.group(2): names[m.group(1)] = m.group(2)
    return names[m.group(1)]
fn = target = None; skip = False
for line in open(sys.argv[1]):
    line = line.rstrip()
    if line.startswith("fn="): fn = name(line[3:])
    elif line.startswith("cfn="): target = name(line[4:])
    elif re.match(r"c?f[lie]=|c?ob=", line): pass
    elif line.startswith("calls="): calls[target] += int(line[6:].split()[0]); skip = True
    elif line[:1] in "+-*0123456789" and line:
        if skip: skip = False
        else: cost[fn] += int(line.split()[1])
units = float(sys.argv[2]); least = float(sys.argv[3]) if len(sys.argv) > 3 else 0.9
for f, c in sorted(cost.items(), key=lambda x: -x[1])[:60]:
    if calls[f] / units >= least: print(f"{cost[f]/units:8.0f} instr {calls[f]/units:6.1f} calls  {f[:110]}")
