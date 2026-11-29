// Node twin of array_freeze_mark_int.velt (#3513): prints array_freeze_mark_int.out (Velt's
// `i64` values are numbers here).
const names = ["a", "b", "c", "d"];
Object.freeze(names);

function setAt(xs, i, v) {
  try {
    xs[i] = v;
    return "written";
  } catch (err) {
    return err.message;
  }
}

function edit(xs, s, e) {
  try {
    xs.splice(s, 1);
    xs.fill("f", s, e);
    xs.copyWithin(s, 0);
    return xs.join(",");
  } catch (err) {
    return err.message;
  }
}

const open = ["p", "q", "r", "s"];
const at = new Map([["q", 1]]);
setAt(open, at.get("q"), "Q");
console.log(open.join(","));
console.log("edit open", edit(open, 1, 2));
console.log("set frozen", setAt(names, 2, "z"));
console.log("splice frozen", edit(names, 1, 3));
const k = 3;
try {
  names.fill("f", k, k);
  console.log("fill frozen", names.join(","));
} catch (err) {
  console.log("fill frozen", err.message);
}
try {
  names.copyWithin(k, 0);
  console.log("copyWithin frozen", "written");
} catch (err) {
  console.log("copyWithin frozen", err.message);
}
console.log(names.join(","), Object.isFrozen(names), Object.isFrozen(open));
