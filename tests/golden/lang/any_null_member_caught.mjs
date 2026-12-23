// check: no leaks
// A read or write of a member of `null` or `undefined` through `any` is a `TypeError` that the
// `catch` of the same function takes, with Node's message (#5594).
let ran = 0;
const arg = () => ++ran;

function member(z) {
  try {
    const x = z.q;
    return `got ${x}`;
  } catch (e) {
    return `${(e).name}: ${(e).message}`;
  }
}

function nested(z) {
  try {
    return `got ${z.q.r}`;
  } catch {
    return "caught";
  }
}

function index(z, i) {
  try {
    return `got ${z[i]}`;
  } catch (e) {
    return `${e instanceof TypeError} ${(e).message}`;
  }
}

function key(z, k) {
  try {
    return `got ${z[k]}`;
  } catch (e) {
    return (e).message;
  }
}

function write(z, v) {
  try {
    z.q = v;
    return `set ${z.q}`;
  } catch (e) {
    return (e).message;
  }
}

function writeAt(z, i) {
  try {
    z[i] = `text ${i}`;
    return `set ${z[i]}`;
  } catch (e) {
    return (e).message;
  }
}

function call(z) {
  try {
    return `got ${z.m(arg())}`;
  } catch (e) {
    return (e).message;
  }
}

function both(z, own) {
  try {
    if (own) {
      throw new RangeError("own");
    }
    return `got ${z.q}`;
  } catch (e) {
    return e instanceof RangeError ? "range" : e instanceof TypeError ? "type" : "other";
  } finally {
    ran += 100;
  }
}

function loop(zs) {
  const out = [];
  for (const z of zs) {
    try {
      out.push(String(z.q));
    } catch {
      out.push("-");
      continue;
    }
  }
  return out.join();
}

async function waits(z) {
  try {
    await null;
    return `got ${z.q}`;
  } catch (e) {
    return (e).message;
  }
}

console.log(member({ q: 1 }), member(null), member(undefined));
console.log(nested({ q: { r: 2 } }), nested({}), nested({ q: null }));
console.log(index([4], 0), index(null, 1), index(undefined, 1.5));
console.log(key({ a: "x" }, "a"), key(null, "a b"));
console.log(write({ q: "old" }, "text"), write(null, "text"), write(undefined, [1, 2]));
console.log(writeAt(["a"], 0), writeAt(null, 2));
console.log(call({ m: (a) => a + 1 }), call(null), ran);
console.log(both({ q: 1 }, false), both(null, false), both(null, true), ran);
console.log(loop([{ q: 1 }, null, { q: "s" }, undefined]));
console.log(await waits({ q: 1 }), await waits(null));
