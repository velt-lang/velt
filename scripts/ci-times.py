#!/usr/bin/env python3
"""How long CI's jobs take: what a job's time limit (`timeout-minutes`) is set from.

    scripts/ci-times.py <since: YYYY-MM-DD> [<workflow file>...]     (default: ci.yml)

Reads the runs created since that day of merge trains (workflow_dispatch), the merge queue, pushes
and schedules with `gh`, and prints for each job, its shards together, how many passed, the median,
95th percentile and longest in minutes, the longest ones cancelled while running, and the number
that failed. A limit is about 1.6 times a job's normal time, so a slow runner fits.
"""

import json
import re
import statistics
import subprocess
import sys
from collections import defaultdict
from datetime import datetime

REPO = "velt-lang/velt"
EVENTS = ("workflow_dispatch", "merge_group", "push", "schedule")


def api(path, key):
    """Every page of a listing."""
    items, page = [], 1
    while True:
        out = subprocess.run(
            ["gh", "api", f"repos/{REPO}/actions/{path}&per_page=100&page={page}"],
            capture_output=True, text=True, encoding="utf-8", check=True)
        got = json.loads(out.stdout)[key]
        items += got
        if len(got) < 100:
            return items
        page += 1


def minutes(job):
    start, end = (datetime.fromisoformat(job[k].replace("Z", "+00:00"))
                  for k in ("started_at", "completed_at"))
    return (end - start).total_seconds() / 60


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    since, workflows = sys.argv[1], sys.argv[2:] or ["ci.yml"]
    groups = defaultdict(dict)
    for workflow in workflows:
        for event in EVENTS:
            for run in api(f"workflows/{workflow}/runs?event={event}&created=>={since}", "workflow_runs"):
                for job in api(f"runs/{run['id']}/jobs?filter=all", "jobs"):
                    done = job["started_at"] and job["completed_at"]
                    # A job cancelled before it got a runner counts its wait as its time.
                    if not done or job["conclusion"] == "skipped" or not job["runner_name"]:
                        continue
                    name = re.sub(r"\b(shard|test|goldens|tests) \d+/", r"\1 */", job["name"])
                    # A re-run lists the earlier attempts' jobs again: keyed, they count once.
                    groups[event, name][run["id"], job["name"], job["started_at"]] = job
    print("event | job | passed: n, median / p95 / max (min) | cancelled: n, longest | failed")
    for (event, name), jobs in sorted(groups.items()):
        times = defaultdict(list)
        for job in jobs.values():
            times[job["conclusion"]].append(minutes(job))
        ok, cut = sorted(times["success"]), sorted(times["cancelled"], reverse=True)
        if ok:
            p95 = ok[max(0, -(-len(ok) * 95 // 100) - 1)]
            passed = f"{len(ok)}, {statistics.median(ok):.0f} / {p95:.0f} / {ok[-1]:.0f}"
        else:
            passed = "0"
        longest = " ".join(f"{t:.0f}" for t in cut[:3])
        print(f"{event} | {name} | {passed} | {len(cut)}, {longest} | {len(times['failure'])}")


main()
