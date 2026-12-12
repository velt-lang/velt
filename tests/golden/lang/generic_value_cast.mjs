// The Node twin of tests/golden/lang/generic_value_cast.velt; its .out is what Node 22 prints.
// A value of a type parameter asserted to a type of fixed shape (`container as string`, and the
// field of an asserted literal, `{ el: container } as Mount`), which TypeScript allows: checked
// at run time as `x as unknown as T` is, so an instantiation whose value is a `T` keeps it
// (#379, sigx's `{ el: container } as MountContext` with `container: HostElement`).

class Div {
  tag() {
    return "div";
  }
}
class Counter {
  n;
  constructor(n) {
    this.n = n;
  }
  get twice() {
    return this.n * 2;
  }
}

function mount (container) {
  const ctx = { el: container, depth: 1 };
  return ctx.el.tag() + ctx.depth;
}
function text (x) {
  return (x).toUpperCase();
}
function count (x) {
  return (x).twice;
}
function step (x) {
  return (x)(3);
}
function size (x) {
  return (x).length;
}
function pair (x) {
  const t = x;
  return t[0] + t[1];
}
function kind (x) {
  const u = x;
  return typeof u === "string" ? "string" : "number";
}

const host = new Div();
console.log(mount(host), mount (new Div()));
console.log(text("abc"), count(new Counter(5)), step((n) => n + 1));
console.log(size([1, 2, 3]), pair(["a", 1]), kind(2), kind("x"));
