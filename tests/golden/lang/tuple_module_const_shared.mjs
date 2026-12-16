// The Node twin of tests/golden/lang/tuple_module_const_shared.velt; its .out is what Node 22
// prints.
import * as lib from "./_tuple_module_const_lib.mjs";
const nn = [1, 2];
const tt = ["a", true];
const ro = [3, 4];

function get() {
  return nn;
}

function setFirst(t, v) {
  t[0] = v;
}

const c = nn;
c[0] = 9;
console.log(nn[0], get()[0]);

const o = { p: nn };
o.p[1] = 5;
console.log(nn[1], get()[1], c[1]);

setFirst(nn, 8);
console.log(nn[0], o.p[0], c[0]);

const t2 = tt;
t2[1] = false;
console.log(tt[0], tt[1]);

const back = get();
back[1] = 6;
console.log(nn.join(","), back.length, ro[0] + ro[1]);

const v = lib.pair;
v[0] = 9;
const w = lib.pair;
w[1] = 7;
console.log(lib.pair.join(","));
