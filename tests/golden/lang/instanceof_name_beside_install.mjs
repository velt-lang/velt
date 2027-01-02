// Another name of an object whose written type is a base class is narrowed by a check, also in a file that installs
// on the workers and where a closure names both (#7147).
const installOnWorkers = () => {};

class B {
  a = 1;
}
class S extends B {
  s = "sub";
}

const x1 = new S();
const x2 = x1;
const x3 = { of: x1 };
const x4 = new S();
const x5 = x4;
if (x2 instanceof S) console.log(x2.s);
const same = () => x1 === x2 && x3.of === x1;
const read = () => {
  if (x5 instanceof S) return x5.s;
  return "none";
};
console.log(same(), read(), x4 === x5);
if (x1.a > 99) installOnWorkers({ n: 1 });
