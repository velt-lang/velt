// Node twin of array_freeze_mark_int.velt (#3513): prints array_freeze_mark_int.out (Velt's
// `i64` values are numbers here).
const names = ["a", "b", "c", "d"];
Object.freeze(names);

function setAt(xs, i, v) {
  xs[i] = v;
}

function edit(xs, s, e) {
  xs.splice(s, 1);
  xs.fill("f", s, e);
  xs.copyWithin(s, 0);
  return xs.join(",");
}

function attempt(what, run) {
  try {
    console.log(what, run());
  } catch (err) {
    console.log(what, err.message);
  }
}

const open = ["p", "q", "r", "s"];
const at = new Map([["q", 1]]);
setAt(open, at.get("q"), "Q");
console.log(open.join(","));
attempt("edit open", () => edit(open, 1, 2));
attempt("set frozen", () => {
  setAt(names, 2, "z");
  return "written";
});
attempt("splice frozen", () => edit(names, 1, 3));
const k = 3;
attempt("fill frozen", () => {
  names.fill("f", k, k);
  return names.join(",");
});
attempt("copyWithin frozen", () => {
  names.copyWithin(k, 0);
  return "written";
});
console.log(names.join(","), Object.isFrozen(names), Object.isFrozen(open));
