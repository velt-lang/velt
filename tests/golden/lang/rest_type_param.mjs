// The Node twin of tests/golden/lang/rest_type_param.velt; its .out is what Node 22 prints.
// A rest parameter typed by a type parameter (`...xs: S` with `S extends unknown[]`, sigx's
// `all(...sources: S)`, #943): a call infers `S` as the tuple of its arguments' types (`[]` for
// none), so each element keeps its own type, and the body reads them through the bound. A
// spread of a tuple type in a tuple type is its elements.
function tuple (...xs) {
  return xs;
}
function count (...xs) {
  return xs.length;
}
function joined (sep, ...parts) {
  let out = "";
  for (const p of parts) out += (out === "" ? "" : sep) + String(p);
  return out;
}

function firstValue (...cells) {
  return cells.length > 0 ? cells[0].value : "none";
}

function call (f, ...args) {
  f(args);
}

const t = tuple(1, "a", true);
console.log(t[0] + 1, t[1].toUpperCase(), t[2] ? "yes" : "no", t.length);
console.log(count(), count(1, 2, 3), tuple().length);
console.log(joined("-", "a", 1, "b"), joined("+"));
console.log(firstValue({ value: 7 }, { value: "x" }), firstValue());
call((xs) => console.log(xs.length, xs[0]), 1, "b");
const tr = ["s", 2, false];
console.log(tr.length, tr[0], tr[1] * 2, tr[2]);
