// `x || a` (`x: T`, `a: any`) is used as a `T` when it is one and as an `any` otherwise (#5458):
// operands run once and in order in both cases, whichever value it holds, also when the variable
// is assigned between two uses or by an operand. Its Node twin is the `.mjs`.
const log = [];

function num(tag, n) {
  log.push(tag);
  return n;
}

function dyn(tag, v) {
  log.push(tag);
  return v;
}

function str(tag, s) {
  log.push(tag);
  return s;
}

function flush() {
  console.log(log.join(" "));
  log.length = 0;
}

function order(n, a) {
  console.log((num("n", n) || dyn("a", a)) + num("r", 1));
  console.log(num("l", 1) + (num("n", n) || dyn("a", a)));
  console.log((num("n", n) || dyn("a", a)) === num("r", 7));
  console.log(num("l", 7) === (num("n", n) || dyn("a", a)));
  console.log(`${str("p", "p")}${num("n", n) || dyn("a", a)}${str("q", "q")}`);
  flush();
}

function calls(s, a) {
  console.log((str("s", s) || dyn("a", a)).slice(num("i", 1), num("j", 3)));
  console.log((str("s", s) || dyn("a", a)).length);
  console.log((str("s", s) || dyn("a", a))[num("i", 1)]);
  flush();
}

function falsy(n, s, b, a) {
  console.log(n || a, s || a, b || a);
  console.log(n ?? a, s ?? a, b ?? a);
  console.log(`${n || a}`, `${s || a}`, (n || a) === a, (s || a) === a);
  console.log(typeof (n || a), typeof (s || a), typeof (b || a));
}

function reassigned(p, q) {
  let n = p || q;
  console.log(n + 1);
  n = "x";
  console.log(n + 1, n.length);
  n = 4;
  console.log(n + (n = "y") + n);
  console.log(n);
  let i = 1;
  let m = p || q;
  console.log(m * (i = 3) + i, (m = 2) * m);
  const next = () => {
    m = m + 1;
    return m;
  };
  console.log(m + next() + m);
}

function captured(p, q) {
  let s = p || q;
  const swap = (v) => {
    s = v;
    return "";
  };
  console.log(s.length + swap("four").length + s.length);
  console.log(s + swap([1, 2]) + s.length);
}

function compound(p, q) {
  let n = p || q;
  n += 2;
  console.log(n);
  n *= 3;
  console.log(n, n++, ++n, n--, n);
  let s = "" || q;
  s += "!";
  console.log(s);
}

class Box {
  n = 1;
  s = "b";
}

function properties(b, o) {
  const v = b || o.v;
  v.n += 2;
  v.n++;
  console.log(v.n++, ++v.n, v.n);
  v.s += "c";
  v["n"] -= 1;
  console.log(v.s, v.n, v === b, v === o.v);
}

function list(l, o) {
  const v = l || o.l;
  v[0] += 5;
  v[1]++;
  v.push(v[0] + v[1]);
  console.log(v[0], v[1], v[2], v.length);
}

order(5, 7);
order(0, 7);
order(0, "7");
calls("hello", null);
calls("", "world");
calls("", "abcd");
for (const a of [0, "", false, NaN, null, undefined, 3, "t"]) {
  falsy(0, "", false, a);
}
falsy(NaN, "x", true, 1);
reassigned(3, null);
reassigned(0, 8);
captured("abc", null);
captured("", "ab");
compound(2, "z");
compound(0, 5);
const box = new Box();
properties(box, {});
console.log(box.n, box.s);
const held = { v: new Box() };
properties(undefined, held);
console.log(held.v.n, held.v.s);
const plain = { v: { n: 1, s: "p" } };
properties(undefined, plain);
console.log(plain.v.n, plain.v.s);
const own = [1, 2];
list(own, {});
console.log(own.length);
const far = { l: [3, 4] };
list(undefined, far);
console.log(far.l.length);

function counted(p, q) {
  let m = p || q;
  const next = () => {
    m = m + 1;
    return m;
  };
  console.log(m + next(), next() + m, m + next() + m, m);
}

counted(2, 0);
counted(0, 2);

function loops(p, o, k) {
  const n = p || o.n;
  const s = "" || o.s;
  let sum = 0;
  let text = "";
  for (let i = 0; i < k; i++) {
    sum = (sum + n * i) % 1000003;
    sum += s.length + (s === "abc" ? 1 : 0);
    text += s;
    text += n;
  }
  console.log(sum, text);
}

loops(0, { n: 7, s: "abc" }, 4);
loops(3, { n: 7, s: "" }, 4);
loops(0, { n: "7", s: [1, 2] }, 4);

// The same with a `let` that is the type of its left side, being assigned again.
function countedTyped(p, q) {
  let m = p || q;
  const next = () => {
    m = m + 1;
    return m;
  };
  console.log(m + next(), next() + m, m + next() + m, m);
}

countedTyped(2, 0);
countedTyped(0, 2);

function lets(a, s, o) {
  let t = 0;
  let i = a || o.from;
  while (i < 10) {
    t += i;
    i++;
  }
  let pad = a || o.from;
  if (pad > 3) {
    pad = 3;
  }
  let out = s || o.s;
  out += "!";
  out = out + "?";
  for (let k = a || o.from; k < 9; k += 2) {
    out += k;
  }
  let first;
  first = s || o.s;
  first += "f";
  let once = a || o.other;
  let word = s || o.other;
  console.log(t, i, pad * 2, out, first, once, word, typeof once);
}

lets(0, "", { from: 7, s: "w", other: { k: 1 } });
lets(5, "v", {});
lets(0, "", { from: 1, s: "", other: undefined });

function keys(x, o) {
  const v = x || o.v;
  for (const k in v) {
    console.log(k, v[k]);
  }
  for (const k in x || o.v) {
    console.log(k);
  }
}

const plainRecord = { a: 1, b: 2 };
keys(null, { v: plainRecord });
keys({ c: 3 }, {});
