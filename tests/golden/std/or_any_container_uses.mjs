// Uses of `x || a` (`x: T`, `a: any`) that a `T` has and an `any` does not (#5458): walking a
// `Map`, a `Set` and a typed array, a write to one, a `RegExp` argument, a generic method, `call`,
// `Promise.all`. Its Node twin is the `.mjs`.
class Gen {
  k = 2;
  gen (x) {
    return `${this.k}:${x}`;
  }
}

function maps(o, x) {
  const v = x || o.v;
  console.log([...v].length);
  for (const [k, n] of v) {
    console.log(k, n);
  }
}

function sets(o, x) {
  const v = x || o.v;
  console.log([...v].length);
  for (const k of v) {
    console.log(k);
  }
}

function bytes(o, x) {
  const v = x || o.v;
  console.log([...v].length);
  v[0] = 9;
  console.log(v[0], v.length);
}

function patterns(o, x) {
  const v = x || o.v;
  console.log("a1b2".replace(v, "-"), "a1b2".split(v).length);
}

function classes(o, x) {
  const v = x || o.v;
  console.log(v.gen(3), v.k);
}

function functions(o, x) {
  const v = x || o.v;
  console.log(v.call(null, 3), v(4));
}

async function promises(o, x) {
  const v = x || o.v;
  const all = await Promise.all([v, v]);
  console.log(all[0], all[1]);
}

maps({ v: new Map([["a", 1]]) }, null);
maps({ v: 0 }, new Map([["b", 2]]));
sets({ v: new Set(["a"]) }, null);
sets({ v: 0 }, new Set(["b", "c"]));
const shared = new Uint8Array(3);
bytes({ v: shared }, null);
console.log(shared[0]);
const own = new Uint8Array(2);
bytes({ v: 0 }, own);
console.log(own[0]);
patterns({ v: /\d/ }, null);
patterns({ v: 0 }, /[a-z]/);
classes({ v: new Gen() }, null);
classes({ v: 0 }, new Gen());
functions({ v: (n) => n + 1 }, null);
functions({ v: 0 }, (n) => n * 2);
await promises({ v: Promise.resolve(5) }, null);
await promises({ v: 0 }, Promise.resolve(6));
