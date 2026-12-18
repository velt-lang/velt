// Node twin of union_member_fields_infer.velt.
function fo(o) {
  return o.t === false ? "none" : o.t[0];
}
console.log(fo({ t: false }));
console.log(fo({ t: ["a", 1, 2] }));

function fh(h) {
  return h.t === false ? "none" : h.t[0];
}
console.log(fh({ t: false }));

function fa(xs) {
  return xs.length;
}
console.log(fa([false]));
console.log(fa([false, false]));

function obj(o, t) {
  return `${o.v} ${t}`;
}
console.log(obj({ v: false }, 3));
console.log(obj({ v: false }, "s"));
console.log(obj({ v: 4 }, 3));

function pair(o) {
  return `${o.v} ${o.w}`;
}
console.log(pair({ v: 0, w: "x" }));
console.log(pair({ w: true, v: 0 }));

function deep(o, t) {
  return `${o.in.v} ${t}`;
}
console.log(deep({ in: { v: "none" } }, 7));

function pn(o) {
  return `${o.in.v} ${o.in.w}`;
}
console.log(pn({ in: { v: 0, w: "x" } }));

function opt(o, t) {
  return `${o.v} ${t}`;
}
console.log(opt({ v: null }, 2));

function alone(o) {
  return o.v === false;
}
console.log(alone({ v: false }));
