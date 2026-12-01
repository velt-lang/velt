// The Node twin of promise_all_shared_later_rejection.velt.
class Failed extends Error {}

async function g(name, x) {
  console.log("run " + name);
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

async function h(name, x) {
  await Promise.resolve(0);
  console.log("ran " + name);
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

async function main() {
  try {
    const qs = [g("c", -1), g("d", 3), g("e", -2)];
    await Promise.all(qs);
    console.log(qs.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  const ws = [g("l", 1), g("m", 2)];
  const xs = await Promise.all(ws);
  console.log(xs.length, ws.length);
  const a = [g("a1", 1), g("a2", -1), g("a3", -2)];
  console.log("race", await Promise.race(a));
  console.log(a.length);
  const b = [g("b1", -1), g("b2", 5), g("b3", -2)];
  console.log("any", await Promise.any(b));
  console.log(b.length);
  const c = [g("c1", -1), g("c2", 5), g("c3", -2)];
  const s = await Promise.allSettled(c);
  console.log("settled", s.length, c.length);
  try {
    const d = [h("d1", -1), h("d2", 3), h("d3", -2)];
    await Promise.all(d);
    console.log(d.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    const d = [h("e1", 1), h("e2", -3), h("e3", -2)];
    console.log("race", await Promise.race(d));
    console.log(d.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  await h("tail", 1);
  console.log("end");
}

main();
