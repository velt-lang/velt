// Node twin of json_walk_stack.velt: prints its .out. `JSON.parseValue(...).revive` is
// `JSON.parse(text, reviver)`; the worker's walks run after a promise turn on Node's one thread,
// and print the same lines under "worker".

class Link {
  v = 0;
  next = null;
}

class Loop {
  n = 1;
  toJSON() {
    return this;
  }
}

const keep = (k, v) => v;

function anyChain(n) {
  let o = { end: true };
  for (let i = 0; i < n; i++) {
    o = { next: o };
  }
  return o;
}

function linkChain(n) {
  let l = new Link();
  for (let i = 0; i < n; i++) {
    const m = new Link();
    m.v = i;
    m.next = l;
    l = m;
  }
  return l;
}

class Nest {
  constructor(inner) {
    this.inner = inner;
  }
  toJSON() {
    try {
      return JSON.stringify(anyChain(this.inner), keep);
    } catch (e) {
      return e instanceof RangeError ? "cut" : e.name;
    }
  }
}

function nested(outer, inner) {
  let o = { bottom: new Nest(inner) };
  for (let i = 0; i < outer; i++) {
    o = { next: o };
  }
  return o;
}

function nestText(n) {
  return "[".repeat(n) + "1" + "]".repeat(n);
}

function reviveNested(outer, inner) {
  const r = JSON.parse(nestText(outer), (k, x) => {
    if (typeof x === "number") {
      try {
        return JSON.parse(nestText(inner), (k2, y) => y);
      } catch (e) {
        return e instanceof RangeError ? "cut" : e.name;
      }
    }
    return x;
  });
  return JSON.stringify(r);
}

function settle(where, what, f) {
  try {
    const s = f();
    console.log(where, what, s.startsWith("{") || s.startsWith("[") ? "ok" : s);
  } catch (e) {
    console.log(where, what, e instanceof RangeError ? "ok" : e.name);
  }
}

function exact(where, what, f) {
  try {
    f();
    console.log(where, what, "written");
  } catch (e) {
    console.log(where, what, e.name);
  }
}

function walks(where) {
  exact(where, "any chain 100", () => JSON.stringify(anyChain(100), keep));
  for (const n of [1000, 3000, 4090]) {
    settle(where, `any chain ${n}`, () => JSON.stringify(anyChain(n), keep));
    settle(where, `class chain ${n}`, () => JSON.stringify(linkChain(n), keep));
  }
  exact(where, "any chain 5000", () => JSON.stringify(anyChain(5000), keep));
  exact(where, "class chain 5000", () => JSON.stringify(linkChain(5000), keep));
  exact(where, "any chain 100000", () => JSON.stringify(anyChain(100000), keep));
  exact(where, "class chain 100000", () => JSON.stringify(linkChain(100000), keep));
  exact(where, "toJSON loop", () => JSON.stringify({ a: new Loop() }, keep));
  const a = { name: "a", b: null };
  const b = { name: "b", a: a };
  a.b = b;
  exact(where, "two-object cycle", () => JSON.stringify(a, keep));
  settle(where, "nested 4000 in 4000", () => JSON.stringify(nested(4000, 4000), keep));
  settle(where, "nested 3000 in 1000, no replacer", () => JSON.stringify(nested(1000, 3000)));
  settle(where, "reviver 4000 in 4000", () => reviveNested(4000, 4000));
  exact(where, "after", () => JSON.stringify({ a: 1 }, keep));
}

walks("main");
await Promise.resolve().then(() => walks("worker"));
