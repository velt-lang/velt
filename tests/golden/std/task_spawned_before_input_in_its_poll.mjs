// Node twin of tests/golden/std/task_spawned_before_input_in_its_poll.velt: `spawn` starts the
// task (a call), so the spawned task's start comes before the read's result.
import { readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { randomUUID } from "node:crypto";

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

async function sa(name) {
  console.log(`${name} start`);
}

async function spawnFirst(path) {
  const s = sa("SA");
  const p = readFile(path);
  spin(150);
  await p;
  console.log("A read");
  await s;
}

async function spawnAfterRead(path) {
  const p = readFile(path);
  const s = sa("SB");
  spin(150);
  await p;
  console.log("B read");
  await s;
}

async function main() {
  const path = `${tmpdir()}/velt-spawn-input-${randomUUID()}`;
  await writeFile(path, "a");
  await spawnFirst(path);
  await spawnAfterRead(path);
  await rm(path);
  console.log("after");
}

main();
