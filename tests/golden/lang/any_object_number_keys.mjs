// Node twin of any_object_number_keys.velt: its .out is this program's output.

function pass(x) {
  return x;
}

const t = pass({ a: 1, "5": "x" });
console.log(t["5"], t[5], 5 in t);
t[7] = 2;
console.log(t[7], t["7"], 7 in t);
t[5] = "y";
console.log(t["5"], delete t[7], t[7]);

const o = { a: 1, "5": "x" };
console.log(o[5], o["5"], 5 in o);
const c = { a: 1, 7: "s" };
console.log(c[7], Object.keys(c));
c[7] = "t";
console.log(c[7], c["7"]);
const i = 7;
console.log(c[i], o[1.5], o[-1]);
const zero = { 0: "zero", "07": "text", b: 1 };
console.log(zero[0], zero[7], zero[-0], zero["07"]);
