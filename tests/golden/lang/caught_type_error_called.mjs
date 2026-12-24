// check: no leaks
// A `TypeError` of a member read of `null` through `any`, of a call of what is no function and of
// a conversion that does not fit leaves the function it is raised in, to the `catch` of a caller
// that takes it, through any number of direct calls (#5594).
class NotFound extends Error {
  id;
  constructor(id) {
    super(`no ${id}`);
    this.name = "NotFound";
    this.id = id;
  }
}

function text(e) {
  return e instanceof NotFound ? `NotFound ${e.id}` : `${(e).name}: ${(e).message}`;
}

function read(z) {
  return z.q;
}

function mid(z) {
  const s = "t" + read(z);
  return s + "!";
}

function called(z) {
  try {
    return mid(z);
  } catch (e) {
    return text(e);
  } finally {
    console.log("finally");
  }
}

// Errors of its own and a `TypeError`, each its class in the `catch`.
function find(z, id) {
  if (id < 0) throw new NotFound(id);
  return z.rows[id].v;
}

function found(z, id) {
  try {
    return `v${find(z, id)}`;
  } catch (e) {
    if (e instanceof NotFound) return `none ${e.id}`;
    return e instanceof TypeError ? `type ${e.message}` : "other";
  }
}

function deep(z, n) {
  if (n === 0) return z.v.w;
  if (n === 77) throw new NotFound(n);
  return deep(z, n - 1) + 1;
}

function recursive(z, n) {
  try {
    return `${deep(z, n)}`;
  } catch (e) {
    return text(e);
  }
}

// The callee's own `finally` and `catch` run first.
function inner(z) {
  try {
    return "i" + mid(z);
  } finally {
    console.log("inner finally");
  }
}

function nested(z, y) {
  try {
    try {
      return inner(z);
    } catch (e) {
      console.log("first", e instanceof TypeError);
      return inner(y);
    }
  } catch (e) {
    return "second " + (e).message;
  }
}

function name(z) {
  return z.name;
}

function loop(zs) {
  let bad = 0;
  for (const z of zs) {
    try {
      if (name(z).length > 1) continue;
      if (z.stop) break;
    } catch {
      bad++;
    }
  }
  return bad;
}

function call(z) {
  return z.f(1);
}

function itself(z) {
  return z(2);
}

function write(z) {
  z.a.b = 3;
}

function kinds(k, z) {
  try {
    if (k === 0) return `${call(z)}`;
    if (k === 1) return `${itself(z)}`;
    write(z);
    return `${z.a.b}`;
  } catch (e) {
    return text(e);
  }
}

// A default argument, a `null` result, a tuple and an object that is not made.
                                      
function point(z) {
  return { x: z.x.y, s: "s" };
}
function maybe(z) {
  return z === 1 ? null : point(z);
}
function pair(z) {
  return ["k", point(z)];
}
function withDefault(z, p = point(z)) {
  return p.x;
}
function results(k, z) {
  try {
    switch (k) {
      case 0:
        return maybe(z)?.s ?? "none";
      case 1: {
        const [a, b] = pair(z);
        return a + b.x;
      }
      default:
        return "d" + withDefault(z);
    }
  } catch (e) {
    return text(e);
  }
}

// `JSON.stringify`'s own `TypeError`, held as an `any`.
class Node1 {
  me = null;
  n = 1;
}
function save(o, id) {
  if (id < 0) throw new NotFound(id);
  return JSON.stringify(o);
}
function saved(o, id) {
  try {
    return save(o, id);
  } catch (e) {
    return e instanceof NotFound ? "none" : (e).message.slice(0, 29);
  }
}

console.log(called({ q: 1 }), called(null), called(undefined));
console.log(found({ rows: [{ v: 3 }] }, 0), found(null, -4), found(null, 1), found({ rows: [] }, 2));
console.log(recursive({ v: { w: 5 } }, 3), recursive({ v: null }, 2), recursive(null, 80));
console.log(nested({ q: 1 }, 0), nested(null, { q: 2 }), nested(null, undefined));
console.log(loop([{ name: "ab" }, null, { name: "c" }, undefined, { name: "d", stop: true }, null]));
for (let k = 0; k < 3; k++) console.log(k, kinds(k, null), kinds(k, { a: null, f: 1 }));
console.log(kinds(0, { f: (x) => x + 1 }), kinds(2, { a: { b: 1 } }));
for (let k = 0; k < 3; k++) console.log(results(k, { x: { y: k } }), results(k, null), results(1, { x: null }));
console.log(results(0, 1));
const loopy = new Node1();
loopy.me = loopy;
console.log(saved({ q: 1 }, 1), saved(1, -1), saved(loopy, 1));
loopy.me = null;
