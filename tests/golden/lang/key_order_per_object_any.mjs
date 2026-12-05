const x = { b: "1", a: 1 };
const y = { a: 2, b: "2" };
const u = x;
console.log(u, y);
const p = u;
console.log(Object.keys(p).join(","), JSON.stringify(p));
const w = { c: true, b: "w", a: 5 };
const pw = w;
console.log(pw, Object.keys(pw).join(","), JSON.stringify(pw));
const qx = { b: "1", a: 1 };
const qy = { a: 2, b: "2" };
const qu = qx;
console.log(qu, qy);
const qs = [qx, qy];
const view = qs;
console.log(JSON.stringify(view));
view[1] = { b: "3", a: 3 };
view.push(qx);
console.log(JSON.stringify(view), qs.length);
for (const q of qs) {
  console.log(Object.keys(q).join(","), q);
}
