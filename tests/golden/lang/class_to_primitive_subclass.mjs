// A value whose static class has no `[Symbol.toPrimitive]` while a subclass declares one: the
// class of the value held decides, for a template literal, `String(x)` and `+` (#5385).
class Base {
  toString() {
    return "base";
  }
}
class Derived extends Base {
  [Symbol.toPrimitive](hint) {
    return `D<${hint}>`;
  }
}
class Plain {}
class PrimSub extends Plain {
  [Symbol.toPrimitive](hint) {
    return 42;
  }
}
function show(b, n, p) {
  return `${b} ${String(b)} ` + b + ` ${n} ` + n + ` ${p} ` + p;
}
console.log(show(new Derived(), new Derived(), new PrimSub()));
console.log(show(new Base(), null, new Plain()));
const u = new Derived();
console.log(`${u}`, "" + u);
