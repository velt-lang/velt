function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
function* g(x) {
  yield helper(x);
  yield* [helper(x + 1)];
}
const it = g(1);
console.log(it.next().value);
const ite = g(3);
console.log([...ite].join());
const gens = [g(1), g(2)];
console.log(gens.map((q) => [...q].join()).join(";"));
class It {
  *[Symbol.iterator]() {
    yield helper(1);
    yield helper(2);
  }
}
console.log([...new It()].join());
