// The Node twin of empty_array_element.velt.
const a = [][0];
const u = [][0];
const n = [][0];
const b = [][0];
console.log(a, u, n, b);

function result() {
  return [][0];
}
const arrow = () => [][0];
async function later() {
  return [][0];
}
function same(x) {
  return x;
}
function or7(x) {
  return x ?? 7;
}
console.log(result(), arrow(), same([][0]), or7([][0]));

const field = { x: [][0] };
const list = [[][0], 1, [][2]];
let v = 1;
v = [][0];
console.log(field, list, v, [][0]);

const text = [][0] ?? "d";
console.log(text.length, [][0] || "e", ![][0], [][0] ? 1 : 2);
console.log([][0] === undefined, [][0] !== undefined, [][0] == null, typeof [][0]);

let count = 0;
const next = () => {
  count += 1;
  return count;
};
const last = [][next()];
console.log(last, [][next()] ?? "none", [][next()] === undefined, count);

// Any index, whole or not, and one such element in place of another.
const none = [][0] ?? [][1];
const odd = [][NaN];
console.log(none, odd, [][1.5] ?? "f", [][0] ?? [][1] ?? "g");

later().then((x) => {
  console.log(x);
});
