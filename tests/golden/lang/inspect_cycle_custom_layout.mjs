// The Node twin of tests/golden/lang/inspect_cycle_custom_layout.velt (the same program without
// its types).
const custom = Symbol.for("nodejs.util.inspect.custom");

class Q {
  [custom]() {
    return "Loud";
  }
}

class Two {
  [custom]() {
    return "Line one\nline two";
  }
}

class Link {
  next = null;
  l = new Q();
  name = "a fairly long name to push it past eighty";
}

class Holder {
  m = new Map();
  q = new Two();
  text = "another fairly long string to make this wide";
}

const a = new Link();
const b = new Link();
a.next = b;
b.next = a;
console.log(a);
console.log("%O", a);
console.log(new Link());
console.log([1, a]);
console.log({ x: b, y: [a] });
const h = new Holder();
h.m.set("self", h);
console.log(h);
console.log([h, a]);
