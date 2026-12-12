// The Node twin of tests/golden/lang/generic_bound_field_hooks.velt (the same program without
// its types).
class J {
  constructor(s) { this.s = s; }
  toJSON() {
    return "j" + this.s.count;
  }
}

class N {
  constructor(s) { this.s = s; }
  toJSON() {
    return this.s.count;
  }
}

class S {
  constructor(s) { this.s = s; }
  toString() {
    return `S(${this.s.name})`;
  }
}

function grow(s) {
  s.count += 1;
  return s;
}

function main() {
  console.log(JSON.stringify({ a: new J({ count: 3 }) }));
  console.log(JSON.stringify(new N({ count: 4 })));
  console.log(JSON.stringify([new N({ count: 1 }), new N({ count: 2 })]));
  console.log(`${new S({ name: "x" })}`);
  console.log(String(new S({ name: "y" })));
  console.log(JSON.stringify(grow({ count: 1 })));
  console.log(JSON.stringify(new J({ count: 5 }), null, 2));
}
main();
