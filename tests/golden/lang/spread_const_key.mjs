// Node twin of spread_const_key.velt.
import { IMPORTED } from "./_spread_const_key/names.mjs";
import * as names from "./_spread_const_key/names.mjs";

const base = { a: 1, "x-y": 9, z: 3 };
const small = { a: 1, k: "s" };
const KEY = "x-y";
const PLAIN = `t-t`;
const COPY = KEY;
const NUMBER = 5;
let changing = "le-t";
const called = ["ca", "ll"].join("-");
const SYMBOL = Symbol("sy");

function show(name, o) {
  console.log(name, JSON.stringify(o));
}

// The later one of two equal keys wins, at the place of the first.
show("after", { ...base, [KEY]: 2 });
show("before", { [KEY]: 2, ...base });
const between = { ...small, [KEY]: 1, ...{ "x-y": "str" }, k: "z" };
show("between", between);
console.log(between["x-y"]);

show("imported", { ...base, [IMPORTED]: 2 });
show("namespace", { ...base, [names.IMPORTED]: 2 });
show("template", { ...base, [PLAIN]: 2 });
show("copy", { ...base, [COPY]: 2 });
show("number", { ...base, [NUMBER]: 2 });
show("let", { ...base, [changing]: 2 });
changing = "other";
show("let", { ...base, [changing]: 2 });
show("call", { ...base, [called]: 2 });
show("quoted", { ...small, "[KEY]": 2 });

// Read by the name and by the constant.
const o = { ...small, [KEY]: 7 };
console.log(o["x-y"], o[KEY], KEY in o, Object.keys(o).join());
for (const [k, v] of Object.entries({ ...small, [KEY]: 1 })) console.log(k, v);

// A method, a function and a symbol.
const m = { ...small, [KEY]() { return 7; } };
console.log(Object.keys(m).join(), m["x-y"](), m[KEY]());
const f = { ...small, [KEY]: () => 8 };
console.log(f["x-y"]());
const s = { ...small, [SYMBOL]: 5, [PLAIN]: 6 };
console.log(s[SYMBOL], s["t-t"], Object.keys(s).join(), JSON.stringify(s));

// In another literal, as an `any`, as a declared type, in functions.
const nested = { ...small, inner: { ...small, [KEY]: { ...small, [IMPORTED]: 1 } } };
show("nested", nested);
console.log(nested.inner[KEY][IMPORTED]);
const loose = { ...small, [KEY]: 1 };
console.log(loose["x-y"], JSON.stringify(loose));
const declared = { ...small, [KEY]: 3 };
show("declared", declared);
function local() {
  const HERE = "he-re";
  return { ...{ a: 1 }, [HERE]: 4, [KEY]: 5 };
}
show("local", local());
function generic(t) {
  return { ...t, [KEY]: 1, [IMPORTED]: 2 };
}
show("generic", generic({ q: 1 }));
show("generic", generic({ "x-y": 9, z: 1 }));
