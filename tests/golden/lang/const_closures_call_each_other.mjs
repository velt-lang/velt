function fixed() {
  const f = (x) => (x <= 0 ? 0 : g(x - 1) + 1);
  const g = (n) => (n <= 0 ? 0 : f(n - 1) + 1);
  return f(5);
}
function rest() {
  const f = (...xs) => (xs[0] <= 0 ? 0 : g(xs[0] - 1) + 1);
  const g = (n) => (n <= 0 ? 0 : f(n - 1) + 1);
  return f(6);
}
function spread() {
  const f = (...xs) => g(...xs);
  const g = (...ns) => (ns[0] <= 0 ? ns.length : f(ns[0] - 1, ...ns));
  return f(3);
}
function withLet() {
  const f = (...xs) => (xs[0] <= 0 ? 0 : g(xs[0] - 1) + 1);
  let g = (n) => (n <= 0 ? 0 : f(n - 1) + 1);
  const first = f(4);
  g = (n) => n * 100;
  return first + f(2);
}
const top = (...xs) => (xs[0] <= 0 ? 0 : later(xs[0] - 1) + 1);
const later = (n) => (n <= 0 ? 0 : top(n - 1) + 1);
console.log(fixed(), rest(), spread(), withLet(), top(7));
