import { open, unlink } from "node:fs/promises";
import { tmpdir } from "node:os";
import { randomUUID } from "node:crypto";

async function openAndClose(path) {
  const file = await open(path, "r");
  await file.close();
}

async function create(path) {
  const file = await open(path, "w");
  await file.close();
}

const keep = Promise.withResolvers();
keep.resolve("x");

class Handle {
  value = 42;
  [Symbol.dispose]() {}
}
class Cabinet {
  items = new Map();
  constructor() {
    this.items.set("a", new Handle());
  }
}
function display(c) {
  return { show: () => c.items.get("a").value };
}

function sink(jobs) {
  return {
    put: (job) => {
      jobs.push(job);
    },
  };
}
async function run() {
  const jobs = [];
  const d = display(new Cabinet());
  sink(jobs).put(async () => {
    await null;
    console.log(d.show());
  });
  for (const job of jobs) await job();
}

const name = `${tmpdir()}/velt-file-${randomUUID()}.txt`;
await create(name);
try {
  await openAndClose(name);
} finally {
  await unlink(name);
}
await run();
