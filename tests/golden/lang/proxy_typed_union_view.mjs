// Node twin of proxy_typed_union_view.velt.

class C {
  n = 2;
}

const pt = new Proxy({ n: 1 }, {});
const m = [pt];
const v1 = m;
const v2 = m;
const v3 = m;
const v4 = m;
console.log(v1[0] === pt, v2[0] === pt, v3[0] === pt, v4[0] === pt, v1[0].n);
console.log(v1.indexOf(pt), v1.includes(pt));

const c = new Proxy(new C(), {});
const cs = [c];
const w1 = cs;
console.log(w1[0] === c, w1.indexOf(c), w1[0].n);

const plain = { n: 3 };
const pm = [plain];
const pv = pm;
console.log(pv[0] === plain);

const a = c;
console.log(a instanceof C);
const u = a;
console.log(u === c, typeof u === "string" ? 0 : u.n);
const x = a;
console.log(x === c);
