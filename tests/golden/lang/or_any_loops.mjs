// Loops that use a `const` of `x || a` (`x: T`, `a: any`; #5458): made once for a `T` and once for
// another value, with labels, returns, closures, `try`, `await` and `yield` in them. Its Node twin
// is the `.mjs`.
function many(p, s, o, k) {
  const n = p || o.n;
  const t = s || o.s;
  const out = [];
  outer: for (let i = 0; i < k; i++) {
    for (let j = 0; j < 3; j++) {
      if (j === 1 && i === 1) {
        continue outer;
      }
      if (i === 4) {
        break outer;
      }
      const inner = "" || o.inner;
      let w = 0;
      while (w < 2) {
        w++;
        out.push(`${n}${t}${inner}${i}${j}`);
      }
    }
  }
  const fs = [];
  for (const x of [1, 2]) {
    fs.push(() => n + x);
    fs.push(() => t + x);
  }
  out.push(fs.map((f) => String(f())).join());
  let m = 0;
  do {
    m++;
    if (n === 3) {
      return "three " + out.length;
    }
  } while (m < 2);
  for (let i = 0; i < 2; i++) {
    try {
      out.push(n.toFixed(1));
    } catch (e) {
      out.push(String(e instanceof TypeError));
    }
  }
  for (let i = 0; i < 1; i++) {
    out.push(typeof n + (n).nope + typeof t);
  }
  return out.join(" ");
}

console.log(many(2, "s", { inner: "i" }, 5));
console.log(many(0, "", { n: 7, s: "dyn", inner: 5 }, 5));
console.log(many(0, "", { n: "seven", s: ["a", "b"], inner: null }, 2));
console.log(many(3, "", { s: "x" }, 2));

async function waits(p, o) {
  const n = p || o.n;
  let s = 0;
  for (let i = 0; i < 3; i++) {
    s += await Promise.resolve(n * i);
  }
  return s;
}

console.log(await waits(0, { n: 4 }), await waits(2, {}), await waits(0, {}));

function* gen(p, o) {
  const n = p || o.n;
  for (let i = 0; i < 2; i++) {
    yield n;
  }
}

console.log([...gen(0, { n: "q" })], [...gen(1, {})]);

// `nope` is no member of a number: the loop is the one for any value.
function members(p, o) {
  const n = p || o.n;
  for (let i = 0; i < 2; i++) {
    console.log(n.nope, n + i);
  }
  const s = "" || o.s;
  for (const c of [s, s + 1]) {
    console.log(c, s.length);
  }
}

members(4, { s: "" });
members(0, { n: { nope: 1, valueOf: () => 5 }, s: [1] });
members(0, { n: 2, s: "four" });
