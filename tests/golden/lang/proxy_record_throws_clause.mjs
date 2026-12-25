// A function whose `throws` clause doesn't allow what a proxy's trap throws compiles, and only
// its own reads lose the error (#5424, #4396): another function's `catch` still takes it.
class Mine extends Error {}

function one(r) {
  if (r.a == 7) {
    throw new Mine("seven");
  }
  return r.a ?? 0;
}

function px(p) {
  if (p.x == 7) {
    throw new Mine("seven");
  }
  return p.x;
}

function main() {
  const h = {
    get(t, k) {
      if (k === "bad") {
        throw new Error("get " + String(k));
      }
      return t[k];
    },
  };
  const a = new Proxy({ a: 1 }, h);
  const r = a;
  const p = new Proxy({ x: 1, bad: 2 }, h);
  try {
    console.log(one(r), px(p), one({ a: 7 }));
  } catch (e) {
    console.log(e.message);
  }
  try {
    console.log(r.bad);
  } catch (e) {
    console.log("record", (e).message);
  }
  try {
    console.log(p.bad);
  } catch (e) {
    console.log("field", (e).message);
  }
}
main();
