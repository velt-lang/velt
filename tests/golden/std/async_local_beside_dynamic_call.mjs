import { open, unlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { randomUUID } from "node:crypto";

class Handle {
  value = 42;
  [Symbol.dispose]() {}
}
function display(h) {
  return { show: () => h.value };
}

async function run() {
  const d = display(new Handle());
  const jobs = [];
  const text = Promise.withResolvers();
  const sink = {
    text: text.resolve,
    add: (job) => {
      jobs.push(job);
    },
  };
  sink.text("one");
  sink.add(async () => {
    await null;
    console.log(d.show());
  });
  for (const job of jobs) await job();
}

const file = `${tmpdir()}/velt-file-${randomUUID()}.txt`;
await writeFile(file, "");
try {
  const reader = await open(file, "r");
  await reader.close();
} finally {
  await unlink(file);
}
await run();
