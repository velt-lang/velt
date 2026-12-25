// check: no leaks
// A `catch` whose `try` throws an error of the program's own takes the `TypeError` of a member of
// `null` or `undefined` read or written through `any` as well (#5594).
class App extends Error {
  code = 7;
}

function text(e) {
  return e instanceof App ? `App ${e.code}` : `${(e).name}: ${(e).message}`;
}

function read(z, bad) {
  try {
    if (bad) throw new App("app");
    const x = z.q;
    return "got " + (x === 1);
  } catch (e) {
    return text(e);
  }
}

function write(z, bad) {
  const list = ["a", "b"];
  try {
    if (bad) throw new App("app");
    z.q = list;
    return "set " + list.length;
  } catch (e) {
    return text(e);
  }
}

function keys(z, k) {
  try {
    if (k === "bad") throw new App("app");
    const x = z[k];
    z[k] = x;
    return "kept";
  } catch (e) {
    return e instanceof App ? "App" : (e).message;
  }
}

function writes(z) {
  try {
    z.n++;
    z.s += "x";
    return `${z.n}${z.s}`;
  } catch (e) {
    return (e).message;
  }
}

function several(zs) {
  let out = "";
  for (const z of zs) {
    const held = "h" + out.length;
    try {
      if (z === 0) throw new App(held);
      z.seen = held;
      out += "s";
    } catch (e) {
      out += e instanceof App ? "a" : "t";
    }
  }
  return out;
}

console.log(read({ q: 1 }, false), read(null, true), read(null, false), read(undefined, false));
console.log(write({ q: ["x"] }, false), write(null, true), write(null, false));
console.log(keys(["x"], 0), keys({ a: 1 }, "a"), keys(null, "bad"), keys(null, "k"), keys(undefined, 2));
console.log(writes({ n: 1, s: "" }), writes(null));
console.log(several([{ seen: "" }, null, 0, undefined, { seen: "x" }]));
