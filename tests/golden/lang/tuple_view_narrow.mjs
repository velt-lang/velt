// Node twin of tuple_view_narrow.velt: the casts are no-ops in TypeScript.
class St {
  checked = false;
}

function widen(p) {
  return p;
}

const pair = [new St(), "a"];
const w = widen(pair);
w[1] = "ret";
const n = w;
n[1] = "narrowed";
console.log(pair[1], w[1], n[1]);
n[0].checked = true;
console.log(pair[0].checked);

const v = pair;
const back = v;
back[1] = "back";
console.log(pair[1], v[1]);

const pn = [1, "x"];
const vn = pn;
const bn = vn;
bn[0] = 5;
console.log(pn[0], vn[0]);

const t = [1, "x"];
const tb = t;
tb[0] = 7;
console.log(t[0], tb[0]);
t[1] = "y";
console.log(tb[1]);

const d = [1, "a"];
const dn = d;
dn[0] = 9;
console.log(d[0], dn[0]);

const arr = [pair];
const el = arr[0];
el[1] = "elem";
console.log(pair[1]);
const cr = widen(pair);
cr[1] = "call";
console.log(pair[1]);
const ns = [pn];
const ne = ns[0];
ne[0] = 11;
console.log(pn[0]);

const fresh = [2, "z"];
fresh[0] = "s";
console.log(fresh[0], fresh[1]);
