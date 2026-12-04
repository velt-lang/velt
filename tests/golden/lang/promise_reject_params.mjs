// The Node twin of tests/golden/lang/promise_reject_params.velt (the same program without its
// types).
class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}

function allOf(xs) { return Promise.all(xs); }
function restAll(...qs) { return Promise.all(qs); }
function pairFirst(t) { return t[0]; }
function unbox(b) { return b.v; }
async function maybe(q) {
  try {
    await q;
    return "ok";
  } catch (x) {
    return "bad";
  }
}
async function run(f) {
  try {
    await f();
    return "ok";
  } catch (x) {
    return "bad";
  }
}

async function show(label, p) {
  try {
    await p;
    console.log(label, "ok");
  } catch (x) {
    console.log(label, "bad", x.message);
  }
}

async function main() {
  const e = new Error("e1");
  await show("allOf1", allOf([Promise.reject(e)]));
  await show("allOf2", allOf([Promise.reject(e), Promise.resolve(4)]));
  await show("rest", restAll(Promise.resolve(5), Promise.reject(e)));
  await show("pair", pairFirst([Promise.reject(e), 2]));
  await show("unbox", unbox(new Box(Promise.reject(e))));
  console.log(await maybe(Promise.reject(e)));
  console.log(await run(() => Promise.reject(e)));
  const nul = [Promise.reject(e), Promise.resolve(1), null];
  let n = 0;
  for (const y of nul) {
    if (y !== null) {
      await y.catch(() => 0);
      n++;
    }
  }
  const nul2 = [Promise.resolve(1), Promise.reject(e), null];
  for (const y of nul2) {
    if (y !== null) {
      await y.catch(() => 0);
      n++;
    }
  }
  console.log(n);
  const ps = [Promise.resolve(1), Promise.resolve(2)];
  const sp = [...ps, Promise.reject(e)];
  const sp2 = [Promise.reject(e), ...ps];
  console.log((await Promise.allSettled(sp)).map((r) => r.status).join(","));
  console.log((await Promise.allSettled(sp2)).map((r) => r.status).join(","));
}
main();
