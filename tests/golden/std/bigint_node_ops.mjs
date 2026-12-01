// The Node twin of tests/golden/std/bigint_node_ops.velt (the same program without its types).
function eqT(p, q) {
  return p === q;
}

function neT(p, q) {
  return p !== q;
}

function tag(v) {
  return typeof v;
}

function attempt(what, f) {
  try {
    console.log(what, f());
  } catch (e) {
    console.log(what, e.name, e.message);
  }
}

console.log(
  BigInt(9007199254740993),
  BigInt(99999999999999999999),
  BigInt(-9007199254740993),
  BigInt(9007199254740992),
  BigInt(-12),
);

let c = BigInt(1);
c++;
++c;
c--;
console.log(c, c++, ++c, c--, --c, c);
const xs = [BigInt(5)];
xs[0]++;
xs[0]--;
xs[0]++;
console.log(xs);

const one = BigInt(1);
const one2 = BigInt("1");
console.log(eqT(one, one2), neT(one, one2), eqT(one, BigInt(2)), neT(one, BigInt(2)));
console.log(tag(BigInt(7)), tag(1), tag("s"), tag([BigInt(1)]));
for (const k of [one2, BigInt(2), BigInt(3)]) {
  switch (k) {
    case one:
      console.log("one");
      break;
    case BigInt(2):
      console.log("two");
      break;
    default:
      console.log("other", k);
  }
}

const zero = BigInt(0);
attempt("div", () => one / zero);
attempt("rem", () => one % zero);
attempt("pow", () => one ** BigInt(-1));
attempt("ok", () => BigInt(7) / BigInt(2));
let x = BigInt(5);
try {
  x /= zero;
} catch (e) {
  console.log("divAssign", e.name, x);
}
for (const r of [2, 36, 1, 37]) {
  try {
    console.log(r, BigInt(255).toString(r));
  } catch (e) {
    console.log(r, e.name, e.message);
  }
}
class Box {
  constructor(v) {
    this.v = v;
  }
  kind() {
    return typeof this.v;
  }
}

function radix(b, r) {
  return b.toString(r);
}

const u = BigInt(3);
const w = "w";
console.log(tag(u), tag(w), typeof u);
console.log(new Box(BigInt(1)).kind(), new Box(BigInt(2)).kind(), new Box(1).kind());
console.log(BigInt(255).toString(undefined), radix(BigInt(255)), radix(BigInt(255), 2));
try {
  console.log(radix(BigInt(255), 40));
} catch (e) {
  console.log(e.name, e.message);
}
class Hex {
  constructor(b) {
    this.b = b;
  }
  toString() {
    return `0x${this.b.toString(16)}`;
  }
}
console.log(`${new Hex(BigInt(255))}`, [BigInt(3), BigInt(1)].sort((p, q) => p.toString(2).length - q.toString(2).length));
console.log("end");
