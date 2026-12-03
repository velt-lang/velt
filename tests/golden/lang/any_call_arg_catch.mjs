// The Node twin of tests/golden/lang/any_call_arg_catch.velt; its .out is what Node 22 prints.
const o = { name: "o" };
const f = function (x) {
  return x;
};
const plain = { m: 5, call: 5 };
try {
  plain.m(o);
} catch (e) {
  console.log("arg", e instanceof TypeError, e.message);
}
try {
  plain.call(o, 1);
} catch (e) {
  console.log("call", e instanceof TypeError, e.message);
}
let held = { k: 1 };
try {
  plain.m(held, o);
} catch (e) {
  console.log("let", e.message);
}
console.log(o.name, held.k, typeof f, f(2));
