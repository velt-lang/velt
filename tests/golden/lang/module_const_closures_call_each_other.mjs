// The Node program of module_const_closures_call_each_other.velt.
const top = (...xs) => (xs[0] <= 0 ? 0 : later(xs[0] - 1) + 1);
const later = (n) => (n <= 0 ? 0 : top(n - 1) + 1);

const first = (x) => (x <= 0 ? 0 : second(x - 1) + 1);
const second = (n) => (n <= 0 ? 0 : first(n - 1) + 1);

console.log(top(3), first(3));
