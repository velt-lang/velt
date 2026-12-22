// Node twin of in_never_made_iface.velt.
class Circle {
  name = "circle";
  label = "round";
  area() {
    return 3;
  }
}
class Dot {
  name = "dot";
  area() {
    return 0;
  }
}
function has(s, k) {
  return k in s;
}
function labelOf(s) {
  if ("label" in s) {
    return s.label;
  }
  return "-";
}
function fromUnknown(v) {
  return v.label;
}
const c = new Circle();
const d = new Dot();
console.log(has(c, "name"), has(c, "label"), has(d, "label"), has(d, "area"), has(d, "nope"));
console.log(labelOf(c), labelOf(d));
console.log(fromUnknown(c));
