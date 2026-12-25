// The text of a class instance in a program where a `Proxy` may stand for one: a subclass's own
// `toString()` and `valueOf()` are called, as without the proxy, which is never made(#5909).
class A {
  n = 1;
}
class B extends A {
  toString() {
    return "B!";
  }
}
class V extends A {
  valueOf() {
    return 42;
  }
  toString() {
    return "V!";
  }
}
class W extends V {
           valueOf() {
    return 7;
  }
}
class G {
  t;
  constructor(t) {
    this.t = t;
  }
}
class H extends G {
  toString() {
    return `H(${this.t})`;
  }
}

function wrap(t) {
  return new Proxy(t , { get: (o , k) => o[k] });
}
export function never(x) {
  wrap(x);
  wrap(x);
}
if(performance.now() < 0) {
  never(null);
}

function show(a , o) {
  console.log(`${a}`, String(a), a + "", "" + a, [a].join(), `${[a, a]}`, "<" + o, `${o}`);
}
function generic(x) {
  return `${x}|${"" + x}|${[x]}`;
}
for(const a of [new A(), new B(), new V(), new W()]) {
  show(a, a);
}
show(new B(), null);
const held = [new A(), new B(), new V(), new W()];
console.log(held.join("|"), generic(held[1]), generic(held[2]));
const g = new H("x");
console.log(`${g}`, "" + g, [g].join());
