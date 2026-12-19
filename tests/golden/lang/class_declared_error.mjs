// Declared fields of a class extending a standard library class (`Error`): the order record
// comes after the std class's fields, whose layout stays, and the keys are Node's.
class E extends Error {
  extra = 1;
}
const e = new E("m");
console.log(Object.keys(e).join(","), "code" in e, Reflect.has(e, "hint"));
e.hint = "h";
e.code = 1;
console.log(Object.keys(e).join(","), "code" in e, e.code, e.hint);
delete e.hint;
console.log(Object.keys(e).join(","), "hint" in e, e.message);
e.hint = undefined;
console.log(Object.keys(e).join(","), "hint" in e);
class F extends E {
  more = 2;
}
const f = new F("n");
f.late = true;
f.code = 3;
const keys = [];
for (const k in f) {
  keys.push(k);
}
console.log(Object.keys(f).join(","), keys.join(","), f instanceof Error, f.message);
const fe = f;
console.log(fe.message, fe instanceof E);
try {
  throw f;
} catch (err) {
  console.log(err.code, err.message);
}
