// The Node twin of tests/golden/std/bigint_global.velt (the same program without its types).
function show(x) {
  return typeof x + " " + x.toString();
}

function kind(x) {
  if (typeof x === "bigint") {
    return "big " + (x * BigInt(2)).toString();
  }
  switch (typeof x) {
    case "number":
      return "num " + x;
    default:
      return "str " + x;
  }
}

function tag(x) {
  switch (typeof x) {
    case "bigint":
      return "bigint";
    default:
      return "string";
  }
}

function attempt(f) {
  try {
    return String(f());
  } catch (e) {
    const err = e;
    return `${err.name}: ${err.message}`;
  }
}

const a = BigInt(10);
const b = BigInt("12345678901234567890");
console.log(show(a), show(b), show(BigInt(true)), show(BigInt(false)), show(BigInt(a)));
console.log(a, b, [a, b], { a, list: [BigInt(-1)] });
console.log(String(a), `${b}`, a + "x", a.toString(16), BigInt(255).toString(2));
console.log(a + b, a * b, b / a, b % a, -a, a - b, ~a);
console.log(a ** BigInt(3), a << BigInt(2), a >> BigInt(1), a & BigInt(3), a | BigInt(5), a ^ BigInt(15));
console.log(BigInt(-5) % BigInt(3), BigInt(7) / BigInt(-2), BigInt(-7) >> BigInt(1));

console.log(a === BigInt(10), a !== b, a == BigInt(10), a != BigInt(10), a === b);
console.log(a < b, b >= a, a > BigInt(10), a <= BigInt(10));
console.log(a < 11, a > 9.5, a <= 10, a >= 10.5, 9.5 < a, 11 <= a, a < NaN, a >= NaN, a < Infinity, a > -Infinity);

console.log(kind(1), kind(BigInt(21)), kind("s"), tag("t"), tag(BigInt(1)));
console.log(BigInt(" 0x1f "), BigInt("-12"), BigInt("+7"), BigInt(""), BigInt("  "), BigInt("0b101"), BigInt("0O17"));
console.log(BigInt(2 ** 60), BigInt(-0), BigInt(1e21), BigInt(Number.MAX_SAFE_INTEGER));
const half = 1.5;
const text = "12x";
console.log(attempt(() => BigInt(half)));
console.log(attempt(() => BigInt(NaN)));
console.log(attempt(() => BigInt(Infinity)));
console.log(attempt(() => BigInt(text)));
console.log(attempt(() => BigInt("1.5")));
console.log(attempt(() => BigInt("-0x10")));
console.log(attempt(() => BigInt("0x")));
console.log(attempt(() => BigInt("0x-10")));
console.log(attempt(() => BigInt("0x 1")));
console.log(attempt(() => BigInt("1e3")));

const xs = [BigInt(3), BigInt(1), BigInt(2)];
xs.sort((p, q) => (p < q ? -1 : p > q ? 1 : 0));
console.log(xs, xs.map((v) => v * v), Number(xs[2]) + 1, typeof BigInt);
console.log(BigInt.asUintN(8, BigInt(257)), BigInt.asIntN(8, BigInt(255)));
let total = BigInt(0);
for (let i = 1; i <= 30; i++) {
  total = total + BigInt(i) ** BigInt(10);
}
console.log(total);
