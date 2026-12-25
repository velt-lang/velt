// `JSON.stringify` of values holding proxies (#5424): the traps run in Node's order, each value read
// when it is written, none after one has thrown, and what it threw reaches a `catch` at any
// distance.

const log = [];

function proxied (name, target, fail) {
  return new Proxy(target, {
    get(t, k) {
      log.push(name + "." + String(k));
      if (k === fail) {
        throw new Error(name + "." + String(k));
      }
      return t[k];
    },
    ownKeys(t) {
      log.push(name + " keys");
      if (fail === "keys") {
        throw new Error(name + " keys");
      }
      return Reflect.ownKeys(t);
    },
  });
}

function rec(name, target, fail) {
  return proxied(name, target, fail);
}

class Hooked {
  id;
  constructor(id) {
    this.id = id;
  }
  toJSON() {
    log.push("toJSON " + this.id);
    return "h" + this.id;
  }
}

// Several calls below the `catch`.
function text (v) {
  return JSON.stringify(v);
}

function middle(r) {
  return "<" + text(r) + ">";
}

function outer(r) {
  return middle(r).slice(1, -1);
}

console.log(outer({ a: 1 }));
try {
  console.log(outer(rec("p", { a: 1, b: 2 }, "")));
  console.log(outer(rec("p", { a: 1, b: 2 }, "b")));
} catch (e) {
  console.log("caught", (e).message);
}
try {
  console.log(outer(rec("p", { a: 1 }, "toJSON")));
} catch (e) {
  console.log("caught", (e).message);
}

// Nested: the first error is the one thrown, and no trap runs after it.
function nested(outerFail, pFail, qFail) {
  const inner = { p: rec("p", { x: 1 }, pFail), q: rec("q", { y: 2 }, qFail) };
  return proxied("n", inner, outerFail);
}

function attempt(name, a, b, c) {
  log.length = 0;
  try {
    console.log(name, text(nested(a, b, c)));
  } catch (e) {
    console.log(name, "caught", (e).message);
  }
  console.log(">", log.join(", "));
}

attempt("nested", "", "", "");
attempt("nested outer q", "q", "keys", "");
attempt("nested p", "", "x", "y");
attempt("nested q", "", "", "y");

function siblings(p, q) {
  log.length = 0;
  try {
    console.log("array", JSON.stringify([p, q]));
  } catch (e) {
    console.log("array", (e).message);
  }
  console.log(">", log.join(", "));
  log.length = 0;
  try {
    console.log("object", text({ one: p, two: q, hooked: new Hooked(1) }));
  } catch (e) {
    console.log("object", (e).message);
  }
  console.log(">", log.join(", "));
  log.length = 0;
  try {
    console.log("indent", JSON.stringify({ p, q }, null, 1));
  } catch (e) {
    console.log("indent", (e).message);
  }
  console.log(">", log.join(", "));
}

siblings(rec("p", { x: 1 }, ""), rec("q", { y: 2 }, ""));
siblings(rec("p", { x: 1 }, "x"), rec("q", { y: 2 }, "y"));

// Held as `any`: an object, an array, one in another.
function dynamic(v) {
  log.length = 0;
  try {
    console.log("any", text(v));
  } catch (e) {
    console.log("any", (e).message);
  }
  console.log(">", log.join(", "));
}

dynamic(proxied("o", { a: 1, u: undefined, h: new Hooked(2) }, ""));
dynamic(proxied("o", { a: [1, proxied("i", { z: 1 }, "z")], b: 2 }, ""));
dynamic(proxied("l", [1, "two", null], ""));
dynamic(proxied("l", [1, 2, 3], "1"));
dynamic([proxied("f", { a: 1 }, "keys"), proxied("g", { a: 1 }, "")]);
const views = proxied("v", { a: proxied("w", { b: 1 }, "b"), c: 1 }, "");
dynamic(views);

// What is thrown arrives as it is: an error of a class of its own, a string. A cycle is Node's error.
class Own extends Error {
  code = 7;
}

const own =
  new Proxy({ a: 1 }, {
    get(t, k) {
      if (k === "a") {
        throw new Own("own");
      }
      if (k === "text") {
        throw "a string";
      }
      return undefined;
    },
  });
const named =
  new Proxy({ text: 1 }, {
    get(t, k) {
      return Reflect.get(own, k);
    },
  });
for (const r of [own, named]) {
  try {
    console.log(outer(r));
  } catch (e) {
    console.log(e instanceof Own ? "own " + e.code : e);
  }
}
const loop = {};
const cyclic = new Proxy(loop, {});
loop.self = cyclic;
try {
  console.log(JSON.stringify(cyclic));
} catch (e) {
  console.log((e).message.split("\n")[0]);
}

async function later(r) {
  await Promise.resolve(0);
  return text(r);
}

async function main() {
  try {
    console.log(await later(rec("late", { a: 1 }, "a")));
  } catch (e) {
    console.log("async", (e).message);
  }
  await later(rec("late", { a: 1 }, "keys")).catch((e) => {
    console.log("rejected", (e).message);
  });
  let done = "";
  try {
    try {
      done = text(rec("f", { a: 1 }, "a"));
    } finally {
      done += "finally";
    }
  } catch (e) {
    console.log(done, (e).message);
  }
}

main();
