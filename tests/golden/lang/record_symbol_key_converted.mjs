// Node twin of record_symbol_key_converted.velt.
const TAG = /* @__PURE__ */ Symbol("tag");
const SAME = /* @__PURE__ */ Symbol("tag");
const LATER = /* @__PURE__ */ Symbol("later");
function pick(o2, k) {
  const r = {};
  r[k] = o2[k];
  return r;
}
function tag(n2) {
  return n2.type + " " + String(n2[TAG]);
}
const proxy = new Proxy({ x: 1 }, {});
console.log(proxy.x, pick({ x: 2, y: 3 }, "x"));
const record = { type: "b", next: null };
record[TAG] = 1;
const a = record;
console.log(tag(a));
const node = a;
const n = node;
console.log(n[TAG], TAG in n, n[SAME], SAME in n, n[LATER], LATER in n);
console.log(Object.keys(n).join(), JSON.stringify(n));
const part = n;
const p = part;
console.log(p[TAG], TAG in p, p[SAME], p.next);
const copy = { ...n };
console.log(copy[TAG], SAME in copy, copy.type);
const own = { ...a };
const o = own;
o[TAG] = 2;
o[LATER] = 3;
console.log(o[TAG], o[LATER]);
delete o[TAG];
console.log(o[TAG], TAG in o, tag(o));
o[TAG] = 4;
console.log(o[TAG], TAG in o);
const bare = { ...a };
const b = bare;
console.log(Object.hasOwn(n, TAG), Object.hasOwn(n, SAME), Object.hasOwn(b, TAG));
console.log(delete b[TAG], b[TAG], TAG in b);
const after = { ...b };
console.log(after[TAG], after.type);
const branded = a;
console.log(branded[TAG], TAG in branded, branded[TAG], Object.keys(branded).join());
const both = { type: "t" };
both[SAME] = "same";
const lacks = both;
const needs = both;
console.log(lacks[TAG], lacks[TAG], needs[SAME], needs[SAME]);
const plain = { type: "p", next: null };
const q = plain;
console.log(q[TAG], TAG in q, "s"[TAG], 5[TAG]);
