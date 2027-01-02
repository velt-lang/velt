import { spawn } from "node:child_process";
spawn("sh", ["-c", "ls -l /proc/$$/fd/0 >&2; cat; echo rc=$? >&2"], { stdio: "inherit" });
