// The Node twin of tests/golden/lang/generic_bound_literal_members_trial.velt; its .out is what Node 22 prints.
class K {
  constructor(v) { this.v = v; }
  toString() { return `K(${this.v.name},${this.v.n ?? "-"})`; }
}
class J {
  constructor(v) { this.v = v; }
  toString() { return `J(${this.v.bump()})`; }
}
console.log(JSON.stringify(new K({ name: "z" })), `${new K({ name: "y" })}`, String(new K({ name: "x" })));
console.log(`${new J({ count: 1, bump() { return 7; } })}`, String(new J({ count: 2, bump: () => 8 })));
