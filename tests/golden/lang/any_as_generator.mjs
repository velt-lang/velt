// A generator held as `any` cast to `Generator<T>` throws what its body throws, wherever the type is
// written: alone, a parameter, a result, in an object type, an array, a union (#5864).
// Node twin: any_as_generator.mjs.
// check: no leaks
function* gen(fail) {
  yield "a";
  if (fail) throw new Error("x");
  yield "b";
}
function read(at, h) {
  if (h === null) {
    console.log(at, "null");
    return;
  }
  try {
    for (const v of h) console.log(at, v);
  } catch (e) {
    console.log(at, "caught", (e).message);
  }
}

const held = gen(true);
try {
  for (const v of held) console.log("loop", v);
} catch (e) {
  console.log("loop caught", (e).message);
}
const fine = gen(false);
for (const v of fine) console.log("fine", v);

const stepped = (gen(true));
console.log(stepped.next().value);
try {
  stepped.next();
} catch (e) {
  console.log("next caught", (e).message);
}
console.log(stepped.next().done);

function* outer(inner) {
  yield "before";
  yield* inner;
  yield "after";
}
read("delegate", outer(gen(true)));
read("delegate", outer(gen(false)));

const arg = gen(true);
read("argument", arg);
function result(x) {
  return x;
}
read("result", result(gen(true)));
function untyped(x) {
  return x;
}
read("untyped", untyped(gen(true)));
function generic (x) {
  return x;
}
read("generic", generic (gen(true)));

                                                                                            
const object = { inner: { items: gen(true), name: "box" }, list: [gen(true), gen(false)] };
const box = object;
read(box.inner.name, box.inner.items);
for (const h of box.list) read("list", h);

const nothing = null;
read("nothing", nothing);
const some = gen(true);
read("some", some);
const either = gen(true);
const text = either;
if (typeof text === "string") console.log("text");
else read("union", text);
                                              
const slot = { k: gen(true) };
const k = (slot).k;
if (typeof k !== "string") read("slot", k);

class Reader {
  items;
  constructor(x) {
    this.items = x;
  }
}
read("field", new Reader(gen(true)).items);

const five = 5;
try {
  for (const v of five) console.log(v);
} catch (e) {
  console.log("not a generator", e instanceof TypeError);
}
