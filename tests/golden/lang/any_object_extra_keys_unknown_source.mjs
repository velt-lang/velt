// A generic method puts an object of its type parameter in an `any`, in a program whose
// conversions keep extra keys: not every type such an object has here is one code runs with
// (#5360).
class Holder {
  constructor(p) {
    this.p = p;
  }
  tag(x) {
    const w = typeof x === "string" ? { s: x } : { v: x };
    return JSON.stringify(w);
  }
}

function make(x) {
  return new Holder([x]);
}

const u = make("q");
console.log(u.tag(4), u.tag("w"));

const read = (s) => s.head;
const source = { d: 1, head: 2 };
console.log(read(source));
