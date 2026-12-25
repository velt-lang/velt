// A promise from a call through `any` runs at once, up to its first `await`, whether the caller
// keeps, drops or awaits it, as in JavaScript: from a function, a method, a function in a field, and
// from a callback passed through `any` whose result its caller drops.
const log = [];
const g = async (t) => {
  log.push("in " + t);
  await null;
  log.push("out " + t);
  return t;
};
const h = g;
class U {
  v(f, t) {
    f(t);
    log.push("after " + t);
  }
  w(f, t) {
    const p = f(t);
    log.push("kept " + t);
    return p;
  }
  m(t) {
    return g(t);
  }
}
const u = new U();
const o = { g };
async function main() {
  h("drop");
  log.push("1");
  const k = h("keep");
  log.push("2");
  void h("void");
  log.push("3");
  o.g("obj");
  log.push("4");
  u.m("meth");
  log.push("5");
  log.push(String(await h("await")));
  log.push("6");
  log.push(String(await k));
  log.push("7");
  u.v(g, "cbv");
  log.push("9");
  const w = u.w(g, "cbw");
  log.push("10");
  log.push(String(await w));
  const bad = async () => {
    throw new Error("rej");
  };
  const b = bad();
  log.push("11");
  try {
    await b;
  } catch (e) {
    log.push((e).message);
  }
  await null;
  await null;
  await null;
  console.log(log.join("\n"));
}
main();
let n = 0;
const add = async () => {
  n += 10;
  await Promise.resolve();
  n += 100;
};
class Drop {
  v(f) {
    f();
  }
  k(f) {
    f();
  }
  t (f) {
    f();
  }
  each(fs) {
    fs.forEach((f) => f());
  }
}
const d = new Drop();
d.v(add);
console.log(n);
d.k(add);
console.log(n);
d.t(add);
console.log(n);
d.each([add, add]);
console.log(n);
const obj = {
  run: (f) => {
    f();
  },
};
obj.run(add);
console.log(n);
const again = add;
again();
console.log(n);
setTimeout(() => console.log(n), 5);
