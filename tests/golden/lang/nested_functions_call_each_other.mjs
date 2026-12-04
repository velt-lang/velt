function run(k) {
  function f(...xs) {
    return xs[0] <= 0 ? k : g(xs[0] - 1) + 1;
  }
  function g(n) {
    return n <= 0 ? k : f(n - 1) + 1;
  }
  return f(5);
}
function plain() {
  function even(n) {
    return n == 0 ? true : odd(n - 1);
  }
  function odd(n) {
    return n == 0 ? false : even(n - 1);
  }
  return even(10) && !odd(10) ? 1 : 0;
}
console.log(run(3), plain());
