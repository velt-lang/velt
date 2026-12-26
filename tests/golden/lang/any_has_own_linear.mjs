// Node twin of any_has_own_linear.velt.
function guarded(o) {
  let n = 0;
  for (const k in o) {
    if (Object.hasOwn(o, k) && Object.prototype.hasOwnProperty.call(o, k)) {
      n++;
    }
  }
  return n;
}
const r = {};
const xs = [];
for (let i = 0; i < 2000; i++) {
  r["k" + i] = i;
  xs.push(i);
}
const any = r;
console.log(guarded(r), guarded(xs), guarded(any));
