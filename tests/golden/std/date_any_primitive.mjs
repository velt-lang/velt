// The Node twin of tests/golden/std/date_any_primitive.velt (#4204).
const T = 1705311000000;
const d = new Date(T);
const later = new Date(T + 60000);
const a = d;
const b = later;

console.log(d);
console.log(a);
console.log([d, later]);
console.log({ when: d, list: [a] });
console.log(String(a) === d.toString(), `${a}` === d.toString(), a + "" === String(d));
console.log(a + 1 === d.toString() + "1", 1 + a === "1" + d.toString());
console.log(a - 0, +a, a * 1, a - b, b - a);
console.log(a < b, a > b, a <= a, a >= b, a == d.toString(), a == T, a === d);
console.log(a.getTime(), a.toISOString(), JSON.stringify(a));

const mixed = [later, d, 3];
console.log(mixed.map((x) => typeof (x + 0)).join(","));
console.log(String(mixed[0]) === later.toString(), `${mixed[1]}` === d.toString());
console.log([later, d].sort((x, y) => x - y).map((x) => x.getTime()).join(","));

const u = Math.random() > 2 ? 1 : d;
console.log(String(u) === d.toString(), `${u}` === d.toString(), u);
const un = [d, "s"];
console.log(un, un.join("|") === d.toString() + "|s");

// A subclass of `Date` is a `Date` to the conversion, with its own `toString()`.
class Stamp extends Date {
  toString() {
    return "stamp";
  }
}
const s = new Stamp(T);
console.log(String(s), s + "!", s - 0, s == "stamp");
