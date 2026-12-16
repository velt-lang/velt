// Node reference for variadic_tuple_shapes.velt (types erased).
function head(t) {
  return t[0] + "#" + t.length;
}

function fwd(t) {
  return head(t);
}

function fwdLonger(t) {
  return head(t) + "+" + (t[1] * 10);
}

function len(t) {
  return t[0] + "=" + t.length;
}

function inObj(o) {
  return o.t[0] + "~" + o.t.length;
}

function hold(h) {
  return h.t[0] + "^" + h.t.length;
}

function many(ts) {
  return ts.map((t) => t[0] + t.length).join(",");
}

function ro(t) {
  return t[0] + "!" + t.length;
}

console.log(fwd(["a", 1, true]), fwd(["b"]));
console.log(fwdLonger(["c", 2, "x", false]), fwdLonger(["d", 3]));
console.log(len(["e", 1, 2]), len(["f"]));
const p = ["g", 5];
console.log(len(p), p[1] + 1);
console.log(inObj({ t: ["o", 1, true] }), hold({ t: ["h", 1] }));
console.log(many([["m", 1], ["n", 2]]));
console.log(ro(["r", 1, 2]));
