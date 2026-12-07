// Node twin of async_settled_at_once.velt (#4535): prints async_settled_at_once.out.
"use strict";

const log = [];

function flush(what) {
  console.log(`${what}: ${log.join(", ")}`);
  log.length = 0;
}

async function now(tag, v) {
  log.push(`run ${tag}`);
  return v;
}

async function throwsNow(tag) {
  log.push(`run ${tag}`);
  throw new Error(`thrown ${tag}`);
}

async function waits(tag, v) {
  log.push(`run ${tag}`);
  await Promise.resolve(0);
  log.push(`resumed ${tag}`);
  return v;
}

async function outer(tag) {
  const inner = now(`${tag}.inner`, 10);
  log.push(`${tag} after inner`);
  return (await inner) + 1;
}

class Counter {
  n = 0;
  async bump(by) {
    this.n += by;
    return this.n;
  }
}

async function main() {
  const a = now("a", 1);
  log.push("after a");
  const b = now("b", 2);
  log.push("after b");
  const sum = (await b) + (await a);
  flush(`stored ${sum}`);

  const ps = [];
  for (let i = 0; i < 5; i++) {
    ps.push(now(`l${i}`, i));
  }
  let total = 0;
  for (const p of ps) {
    total += await p;
  }
  console.log(`loop ${total} ${log.length}`);
  log.length = 0;

  const dropped = now("dropped", 9);
  flush("dropped");

  const t = throwsNow("t");
  log.push("after t");
  try {
    await t;
  } catch (e) {
    log.push(`caught ${e.message}`);
  }
  flush("throws");

  const all = await Promise.all([now("x", 1), now("y", 2), now("z", 3)]);
  flush(`all ${all.join("+")}`);
  const settled = await Promise.allSettled([now("ok", 4), throwsNow("bad")]);
  flush(`allSettled ${settled.map((s) => s.status).join(" ")}`);
  try {
    await Promise.all([now("first", 5), throwsNow("second")]);
  } catch (e) {
    log.push(`all rejected ${e.message}`);
  }
  flush("all with a throw");

  const w = waits("w", 3);
  log.push("after w");
  const wv = await w;
  flush(`waits ${wv}`);

  const o = outer("o");
  log.push("after o");
  const ov = await o;
  flush(`nested ${ov}`);

  const c = new Counter();
  const c1 = c.bump(2);
  const c2 = c.bump(3);
  console.log(`methods ${await c2} ${await c1} ${c.n}`);

  const late = now("late", 6);
  await Promise.resolve(0);
  await waits("between", 0);
  log.push(`late ${await late}`);
  flush("claimed later");
}

main();
