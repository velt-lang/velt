// Node reference for variadic_tuple_type_param.velt (types erased).
function describe(t) {
  return t[0] + "/" + t.length;
}

function ends(t) {
  return t[0] + "/" + t.length;
}

function keyOf(key) {
  const k = key();
  if (k === null) return "idle";
  return k[0] + ":" + k.length;
}

function pass(t) {
  return t;
}

console.log(describe(["a", 1, true]), describe(["b"]));
console.log(ends(["x", 1, 2, true]), ends(["y", false]));
console.log(keyOf(() => ["user", 7]), keyOf(() => ["user", 7, "x"]));
const on = true;
console.log(keyOf(() => (on ? ["post", 1] : null)));

const p = pass(["a", 2, "c"]);
console.log(p[1] * 2, p[2].toUpperCase(), p.length);
const e = pass(["only"]);
console.log(e[0], e.length);

const short = ["s", 1];
const long = ["l", 1, 2];
for (const pickLong of [false, true]) {
  const u = pickLong ? long : short;
  const r = pass(u);
  const shown = r;
  console.log(shown);
}
