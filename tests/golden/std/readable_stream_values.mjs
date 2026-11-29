// The Node twin of tests/golden/std/readable_stream_values.velt: the same program with its types
// removed.
function numbers(log, name) {
  return new ReadableStream({
    start: (c) => {
      c.enqueue(1);
      c.enqueue(2);
      c.enqueue(3);
      c.close();
    },
    cancel: (reason) => {
      log.push(name + " cancel");
    },
  });
}

async function early(preventCancel) {
  const log = [];
  const s = numbers(log, "s");
  const it = preventCancel === null ? s.values() : s.values({ preventCancel });
  for await (const v of it) {
    log.push("v" + v);
    break;
  }
  log.push("locked " + s.locked);
  if (!s.locked) {
    const r = await s.getReader().read();
    log.push(`rest ${r.done ? "done" : r.value}`);
  }
  return log.join(" ");
}

async function main() {
  console.log(await early(true));
  console.log(await early(false));
  console.log(await early(null));

  const log = [];
  const all = numbers(log, "all");
  for await (const v of all.values({ preventCancel: true })) {
    log.push("v" + v);
  }
  log.push("locked " + all.locked);
  console.log(log.join(" "));

  const held = numbers(log, "held");
  const reader = held.getReader();
  try {
    held.values();
    console.log("no error");
  } catch (e) {
    console.log(e.name, e.message);
  }
  reader.releaseLock();

  // The iterator is its own async iterable, as Node's.
  const s2 = numbers(log, "s2");
  const it = s2.values({ preventCancel: true });
  console.log(it[Symbol.asyncIterator]() === it);
  const first = await it.next();
  console.log(first.value, first.done);
  const ret = await it.return();
  console.log(ret.done, s2.locked);
}

main();
