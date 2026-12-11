import { spawnSync } from "node:child_process";

const r = spawnSync("true", [], { encoding: "utf8", input: "x".repeat(1048576) });
console.log(`child printed ${r.stdout.length} bytes`);
console.log("the parent is still running");
