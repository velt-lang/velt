// Node twin of tests/golden/std/task_woken_by_input_in_its_poll.velt: `spawn` starts the task (a
// call), `yieldNow` is a `setImmediate` turn. Node runs the reads' results in the order they
// ended: A's, which ended during A's synchronous spin, before B's.
import { readFile, rm, writeFile } from "node:fs/promises";
import { writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { randomUUID } from "node:crypto";

function spin(ms) {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
}

async function readB(fifo) {
  await readFile(fifo);
  console.log("B");
}

async function readAfterInput(path, fifo) {
  await readFile(path);
  await readA(path, fifo);
}

async function readA(path, fifo) {
  const p = readFile(path);
  spin(250);
  writeFileSync(fifo, "b");
  spin(150);
  await p;
  console.log("A");
}

async function run(path, fifo, first) {
  const tb = readB(fifo);
  await new Promise((r) => setImmediate(r));
  const ta = first ? readA(path, fifo) : readAfterInput(path, fifo);
  await ta;
  await tb;
}

async function main() {
  const base = `${tmpdir()}/velt-input-order-${randomUUID()}`;
  const path = `${base}.a`;
  const fifo = `${base}.fifo`;
  await writeFile(path, "a");
  execFileSync("mkfifo", [fifo]);
  await run(path, fifo, true);
  await rm(fifo);
  execFileSync("mkfifo", [fifo]);
  await run(path, fifo, false);
  await rm(path);
  await rm(fifo);
  console.log("after");
}

main();
