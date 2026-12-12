// The Node twin of tests/golden/lang/proxy_generic_field_write.velt (the same program without
// its types).
class TrapError extends Error {}

function grow(s, by) {
  s.count = by;
}

function bump(s, by) {
  s.count += by;
  return s.count;
}

function put(s, k, v) {
  s[k] = v;
}

function bumpKey(s, k, by) {
  s[k] += by;
}

async function growLater(s, by) {
  await Promise.resolve(0);
  s.count = by;
}

class Shown {
  constructor(s) { this.s = s; }
  toString() {
    this.s.count = 3;
    return `shown ${this.s.count}`;
  }
}

function make() {
  return new Proxy({ count: 1, name: "a" }, {
    set(t, k, v, r) {
      if (k === "count" && v === 7) {
        throw new TrapError("no seven");
      }
      return Reflect.set(t, k, v, r);
    },
  });
}

async function main() {
  const g = make();
  const plain = { count: 1, name: "p" };
  try {
    grow(g, 7);
  } catch (e) {
    console.log("grow caught", e instanceof TrapError);
  }
  grow(g, 2);
  grow(plain, 7);
  console.log("after grow", g.count, plain.count);
  try {
    bump(g, 5);
  } catch (e) {
    console.log("bump caught", e instanceof TrapError);
  }
  console.log("bump", bump(plain, 5));
  try {
    put(g, "count", 7);
  } catch (e) {
    console.log("put caught", e instanceof TrapError);
  }
  try {
    bumpKey(g, "count", 5);
  } catch (e) {
    console.log("bumpKey caught", e instanceof TrapError);
  }
  try {
    await growLater(g, 7);
  } catch (e) {
    console.log("async caught", e instanceof TrapError);
  }
  console.log(`${new Shown(plain)}`, `${new Shown(g)}`);
  console.log("end", g.count, plain.count);
}
main();
