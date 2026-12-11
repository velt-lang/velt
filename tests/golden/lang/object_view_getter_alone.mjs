// Node twin of object_view_getter_alone.velt.
let n = 1;
const ro = {
  get value() {
    return n;
  },
};
const y = ro;
try {
  (y).value = 3;
} catch {}
console.log(n, ro.value);
const only = {
  set value(v) {
    n = v;
  },
  k: 1,
};
const z = only;
(z).k = 4;
console.log(only.k, n);
