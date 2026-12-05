// The Node twin of tests/golden/std/json_stringify_argument_order.velt.

const order = [];
class O {
  toJSON() {
    order.push("toJSON");
    return 1;
  }
}
function v() {
  order.push("value");
  return { a: new O(), b: new O() };
}
function s() {
  order.push("space");
  return 2;
}
function ss() {
  order.push("space");
  return "--";
}
function rep(k, x) {
  order.push("rep:" + k);
  return x;
}
function r() {
  order.push("replacer");
  return rep;
}
function anyRep(k, x) {
  order.push("this:" + k);
  return x;
}
function show(text) {
  console.log(text.split("\n").join("|"), order.join(","));
  order.length = 0;
}
show(JSON.stringify(v(), null, s()));
show(JSON.stringify(v(), null, ss()));
show(JSON.stringify(v(), null, s()));
show(JSON.stringify(v(), r(), s()));
show(JSON.stringify(v(), r(), ss()));
show(JSON.stringify(v(), anyRep, s()));
show(JSON.stringify(v(), null, 0.5));
show(JSON.stringify(v(), ["a"], 0.5));
show(JSON.stringify(v(), null));
show(JSON.stringify(v(), r()));
// A literal `undefined` replacer is none, as `null` is.
show(JSON.stringify(v(), undefined, s()));
show(JSON.stringify(v(), undefined, ss()));
show(JSON.stringify(v(), undefined, s()));
show(JSON.stringify(v(), undefined, ss()));
show(JSON.stringify(v(), undefined));
