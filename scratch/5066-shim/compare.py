"""#5066: strace -c's counts beside the shim's (its last snapshot), as system calls: compare.py <strace -c
output> <shim counts>. A call strace counts that the shim has no wrapper for shows with shim 0; the clock's
vDSO calls make no system call, so neither counts them."""
import sys
from collections import defaultdict

# the shim's kinds, as the system call each one is
AS = {
    "read_socket": "read", "read_eventfd": "read", "read_pipe": "read", "read_other": "read",
    "write_socket": "write", "write_eventfd": "write", "write_pipe": "write", "write_other": "write",
    "writev": "writev", "recv": "recvfrom", "recv_nothing": "recvfrom", "recvmsg": "recvmsg",
    "send": "sendto", "send_partial": "sendto",
    "epoll_look_got": "epoll_wait", "epoll_look_nothing": "epoll_wait", "epoll_timed_got": "epoll_wait",
    "epoll_timed_nothing": "epoll_wait", "epoll_until": "epoll_wait", "epoll_ctl": "epoll_ctl",
    "futex_wait_woken": "futex", "futex_wait_timedout": "futex", "futex_wait_other": "futex",
    "futex_wake_someone": "futex", "futex_wake_nobody": "futex", "futex_other": "futex",
    "syscall_other": "syscall (other)", "sched_yield": "sched_yield", "poll": "poll", "sleep": "clock_nanosleep",
    "accept": "accept4", "close": "close", "shutdown": "shutdown", "eventfd_new": "eventfd2",
}
SAME = {"epoll_pwait": "epoll_wait", "ppoll": "poll", "nanosleep": "clock_nanosleep"}

strace = defaultdict(int)
for line in open(sys.argv[1]):
    p = line.split()
    if len(p) >= 5 and p[-1] not in ("total", "syscall") and p[3].isdigit():
        strace[SAME.get(p[-1], p[-1])] += int(p[3])
    elif len(p) == 4 and p[2].isdigit() and p[-1] not in ("total", "syscall"):
        strace[SAME.get(p[-1], p[-1])] += int(p[2])

shim = defaultdict(int)
last = []
for line in open(sys.argv[2]):
    p = line.split()
    if p and p[0] == "T":
        last = []
    elif len(p) == 5 and p[1] != "shim-dump":
        last.append(p)
for p in last:
    shim[AS.get(p[2], p[2])] += int(p[3])

print(f"{'system call':18} {'strace':>9} {'shim':>9}")
for name in sorted(set(strace) | set(shim), key=lambda n: -max(strace.get(n, 0), shim.get(n, 0))):
    print(f"{name:18} {strace.get(name, 0):9} {shim.get(name, 0):9}")
