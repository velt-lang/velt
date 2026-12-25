// The Node twin of for_start_narrowed.velt.
class N {
  v;
  next;
  constructor(v, next = null) {
    this.v = v;
    this.next = next;
  }
}
const list = new N(1, new N(2, new N(3)));

function truthy(h) {
  let s = 0;
  for (let p = h; p; p = p.next) s += p.v;
  return s;
}
function declaredBefore(h) {
  let s = 0;
  let p;
  for (p = h; p; p = p.next) s += p.v;
  return p === null ? `ended ${s}` : "not";
}
function negated(h) {
  let s = 0;
  for (let p = h; !!p; p = p.next) s += p.v;
  return s;
}
function inTheBody(h) {
  let s = 0;
  for (let p = h;; p = p.next) {
    if (!p) break;
    s += p.v;
  }
  return s;
}
function steppedInTheBody(h) {
  let s = 0;
  for (let p = h; p;) {
    s += p.v;
    p = p.next;
  }
  return s;
}
function withContinue(h) {
  let s = 0;
  for (let p = h; p; p = p.next) {
    if (p.v === 2) continue;
    s += p.v;
  }
  return s;
}
function nullAtContinue(h) {
  let s = 0;
  for (let p = h; p;) {
    s += p.v;
    if (p.v === 2) {
      p = null;
      continue;
    }
    p = new N(p.v + 1);
  }
  return s;
}
function inASwitch(h) {
  let s = 0;
  for (let p = h; p; p = p.next) {
    switch (p.v) {
      case 2:
        continue;
      default:
        s += p.v;
    }
  }
  return s;
}
function nested(h) {
  let s = 0;
  for (let p = h; p; p = p.next) for (let q = p; q; q = q.next) s += q.v;
  return s;
}
function chained(h) {
  let s = 0;
  for (let p = h; p?.v; p = p.next) s += p.v;
  return s;
}
function captured(h) {
  const fs = [];
  for (let p = h; p; p = p.next) {
    const q = p;
    fs.push(() => q.v * 2);
  }
  return fs.reduce((a, f) => a + f(), 0);
}
function element(xs) {
  let s = 0;
  for (let p = xs[0]; p; p = p.next) s += p.v;
  return s;
}
console.log(truthy(list), declaredBefore(list), negated(list), inTheBody(list));
console.log(steppedInTheBody(list), withContinue(list), nullAtContinue(list), inASwitch(list));
console.log(nested(list), chained(list), captured(list), element([list]));

function optional(h) {
  let s = 0;
  for (let p = h; p; p = p.next) s += p.v;
  return s;
}
console.log(optional({ v: 1, next: { v: 4 } }));
function* values(h) {
  for (let p = h; p; p = p.next) yield p.v;
}
console.log([...values(list)].join());
async function later(h) {
  let s = 0;
  for (let p = h; p; p = p.next) s += await Promise.resolve(p.v);
  return s;
}
let whole = 0;
for (let p = list; p; p = p.next) whole += p.v;
console.log(whole);

// A union: the test is made each time.
function union(h) {
  let out = "";
  for (let t = h; typeof t === "string"; t = t.length > 1 ? t.slice(1) : 7) out += t;
  return out;
}
console.log(union("abc"));

// Every value is of the start's type: the variable keeps it.
const longer = (c) => c + "b";
function kept() {
  let out = "";
  for (let c = "a"; c.length < 4; c = longer(c)) out += c.length;
  for (let c = "a"; c.length < 4;) {
    out += c.length;
    c = longer(c);
  }
  for (let c = "a"; c.length < 6;) {
    c = longer(c);
    if (c.length === 3) continue;
    out += c.length;
    c = longer(c);
  }
  for (let t = 1; t < 5; t += 2) out += t * 2;
  return out;
}
console.log(kept());
function leftNull(h, at) {
  let p;
  for (p = h; p.v < 9; p = new N(p.v + 1)) {
    if (p.v === at) {
      p = null;
      break;
    }
  }
  return p ? `n${p.v}` : "null";
}
console.log(leftNull(list, 2), leftNull(list, 99));
later(list).then((n) => console.log(n));
