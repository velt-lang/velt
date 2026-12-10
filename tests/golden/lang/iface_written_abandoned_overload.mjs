// Writes through `HasO` checked only under an overload candidate that is abandoned (a part of
// `o`, then `o` whole): the arrow's `x` is a `HasO` in the first candidate, which doesn't fit
// (`tag` is a number), and a `P` in the one called. An object literal made a `HasO` afterwards
// gives `o` with a getter and no setter: no error, since no write through `HasO` stays.

class P {
  o = { v: 1 };
}
function run(f, tag) {
  if (typeof tag === "number") {
    const p = new P();
    f(p);
    return p.o.v;
  }
  return -1;
}
function main() {
  console.log(run((x) => {
    x.o.v = 5;
  }, 2));
  console.log(run((x) => {
    x.o = { v: 6 };
  }, 3));
  const lit = {
    get o() {
      return { v: 7 };
    },
    m() {
      return 4;
    },
  };
  console.log(lit.o.v, lit.m());
}
main();
