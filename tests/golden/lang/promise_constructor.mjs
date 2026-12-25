// The Node twin of promise_constructor.velt (#6550); its .out is what Node 22 prints.
// The constructor of a promise held as `any` or `object` is `Promise`, by name, compared with the
// name `Promise`, and compared with those of other values.
const p = Promise.resolve(1);
const a = p;
const o = p;
console.log(a.constructor.name, o.constructor.name, a.constructor === Promise);
console.log((o.constructor ) === Object, o.constructor === Promise);

async function later() {
  return "x";
}

const values = [later(), new Map                (), { a: 1 }, [1], 2, "s"];
for (const v of values) {
  console.log(v.constructor === Promise, v.constructor === Object, v.constructor.name);
}

const seen = new Set         ([a.constructor, values[0].constructor, Promise]);
console.log(seen.size, typeof a.constructor, String(values[2].constructor === a.constructor));
const own = { constructor: "own" };
console.log(own.constructor, own.constructor === Promise);

function f(Promise ) {
  const s      = "p";
  return s === Promise;
}

console.log(f("p"), f("q"));
