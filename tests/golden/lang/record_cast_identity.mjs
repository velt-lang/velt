// The Node twin of tests/golden/lang/record_cast_identity.velt; its .out is what Node 22 prints.
// The record an object is cast to is the object, also to `===` (#6427).
const made = new Proxy({}, {});
const o = { a: "x" };
const r = o;
console.log(r === o);
