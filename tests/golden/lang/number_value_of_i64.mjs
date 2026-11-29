// The Node twin of tests/golden/lang/number_value_of_i64.velt; its .out is what Node 22 prints.
const d = 9007199254740993n;
console.log(String(d.valueOf()));
const a = d.valueOf();
const b = a;
console.log(String(b + 1n));
let e = -9007199254740995n;
console.log(String(e.valueOf()));
const s = 12;
const u = 7;
const k = s.valueOf();
const m = u.valueOf();
console.log(String(k), String(m));
