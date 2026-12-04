// The Node twin of tests/golden/lang/promise_join_elements.velt (the same program without its
// types).
class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}

function firstOf(xs) { return xs[0]; }
function pairOf(t) { return t[0]; }
function restAll(...qs) { return Promise.all(qs); }
function unbox(b) { return b.v; }

async function f1() {
  throw new Error("f1");
}

async function settle(label, p) {
  try {
    await p;
    console.log(label, "ok");
  } catch (x) {
    console.log(label, "bad", x.message);
  }
}

async function main() {
  await settle("arr", firstOf([Promise.reject(new Error("arr"))]));
  const xs = [Promise.reject(new Error("x"))];
  await settle("var", firstOf(xs));
  await settle("mix", firstOf([Promise.reject(new Error("a")), Promise.resolve(5)]));
  await settle("tuple", pairOf([Promise.reject(new Error("tp")), Promise.resolve(1)]));
  await settle("f1 arr", firstOf([f1(), Promise.resolve(5)]));
  await settle("f1 tuple", pairOf([f1(), Promise.resolve(1)]));
  await settle("f1 box", unbox(new Box(f1())));
  await settle("f1 rest", restAll(Promise.resolve(1), f1()));
  const ys = [...xs, Promise.resolve(3)];
  console.log((await Promise.allSettled(ys)).map((r) => r.status).join(","));
  const oks = [Promise.resolve(1), Promise.resolve(2)];
  const both = [...xs, ...oks];
  const both2 = [...oks, ...xs];
  console.log((await Promise.allSettled(both)).map((r) => r.status).join(","));
  console.log((await Promise.allSettled(both2)).map((r) => r.status).join(","));
  const nested = [[Promise.reject(new Error("n"))], [Promise.resolve(1)]];
  console.log(await nested[0][0].catch((e) => 0), await nested[1][0]);
  const flag = xs.length > 0;
  const one = flag ? Promise.reject(new Error("t")) : Promise.resolve(1);
  console.log(await one.catch(() => 7));
  const typed = [Promise.reject(new Error("v")), Promise.resolve(2)];
  console.log((await Promise.allSettled(typed)).map((r) => r.status).join(","));
  const opt = [null, Promise.reject(new Error("o")), Promise.resolve(1)];
  let n = 0;
  for (const p of opt) {
    if (p !== null) {
      n += await p.catch(() => 10);
    }
  }
  console.log(n);
  const sa = await Promise.allSettled([...[f1()], Promise.resolve(3)]);
  const sb = await Promise.allSettled([...[Promise.resolve(2)], Promise.reject(new Error("s"))]);
  console.log(sa.map((r) => r.status).join(","), sb.map((r) => r.status).join(","));
  const rows = [[Promise.reject(new Error("r"))], [Promise.resolve(1)], [f1()]];
  let m = 0;
  for (const row of rows) {
    for (const p of row) {
      m += await p.catch(() => 10);
    }
  }
  console.log(m);
  const holes = [[Promise.reject(new Error("h"))], null, [Promise.resolve(2)]];
  let k = 0;
  for (const row of holes) {
    if (row !== null) {
      k += await row[0].catch(() => 20);
    }
  }
  console.log(k);
}
main();
