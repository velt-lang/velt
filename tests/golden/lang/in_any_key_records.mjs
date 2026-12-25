// `k in r` with an `any` key (#5441) on a view of an object, a record without a prototype and a
// number-keyed record, across an `await` and in a generic function.
class C {
  x = 1;
  run() {}
}

const view = (new C());
for (const k of ["x", "run", "zz", 1, "toString"]) {
  console.log(k in view);
}
const bare = Object.create(null);
bare.a = 1;
for (const k of ["a", "toString", null]) {
  console.log(k in bare);
}

async function f(k, r) {
  return (await k) in r;
}

console.log(await f(Promise.resolve("a"), { a: 1 }));

async function g(k, r) {
  return k in (await r);
}

console.log(await g(7, Promise.resolve({ "7": 1 })));

function h(k, r) {
  return k in r;
}

console.log(h("a", { a: "x" }), h(1, { a: 2 }));
const dict = { 1: "one" };
const n = 1;
console.log(n in dict);
let count = 0;
while ((count) in dict || count < 1) {
  count++;
}
console.log(count);
