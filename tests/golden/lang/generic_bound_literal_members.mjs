// The Node twin of tests/golden/lang/generic_bound_literal_members.velt; its .out is what Node 22 prints.
class K {
  constructor(v) {
    this.v = v;
  }
  n() {
    return this.v.n ?? -1;
  }
}
function readN(v) {
  return `${v.name}:${v.n ?? "none"}:${v.n === undefined}`;
}
class Named {
  name = "cls";
}
class M {
  constructor(v) {
    this.v = v;
  }
}
class Calc {
  constructor(v) {
    this.v = v;
  }
  run() {
    return this.v.add(this.v.base);
  }
}
function twice(v) {
  return v.add(v.add(v.base));
}
class Opt {
  constructor(v) {
    this.v = v;
  }
  run() {
    return `${this.v.tag} ${this.v.bump === undefined}`;
  }
}
console.log(new K({ name: "k" }).v.name, new K({ name: "k" }).n());
console.log(new K({ name: "j", n: 4 }).n());
console.log(readN({ name: "a" }), readN({ name: "b", n: 2 }), readN(new Named()));
console.log(new M({ count: 5, bump() { return 10; } }).v.bump());
console.log(new Calc({ base: 3, add(x) { return x * 2; } }).run());
console.log(new Calc({ base: 4, add: (x) => x + 1 }).run());
console.log(twice({ base: 1, add(x) { return x + 10; } }));
console.log(new Opt({ tag: "t" }).run());
const k = new K({ name: "s" });
console.log(JSON.stringify(k.v), `${k.v.name}`, String(k.n()));
