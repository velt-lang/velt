// Literals held as `any` whose methods give each other, cast to interfaces whose methods give
// each other's interface or pass it to a callback.
function even(n) {
  return {
    get v() {
      return n;
    },
    next() {
      return odd(n + 1);
    },
    visit(f) {
      return f(odd(n + 1));
    },
  };
}
function odd(n) {
  return {
    get v() {
      return n;
    },
    twice: n * 2,
    next() {
      return n > 4 ? null : even(n + 1);
    },
  };
}
const a = even(0);
console.log(a.v, a.next().v, a.next().twice);
console.log(a.next().next()?.next().v);
console.log(a.visit((x) => `odd ${x.v} ${x.next()?.v}`), a.visit((x) => x.twice));
console.log(even(4).next().next());
