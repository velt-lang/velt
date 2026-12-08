// The Node twin of tests/golden/lang/inspect_symbol_key_record_text.velt (the same program
// without its types). Run it with Node 26: Node 22 writes symbol keys as `[Symbol(k)]`.
const k = Symbol("k");
const odd = Symbol("a\nb] it's \\");
const plain = Symbol("tag]x");
const open = Symbol("x[y");
const paren = Symbol("p(q");

class C {
  a = 2;
  [k] = 1;
}

class D {
  label = "a label that is long enough to need breaking the object up";
  [plain] = "t";
}

console.log({ a: 2, [k]: 1 });
console.log(new C());
console.log("%o", { [k]: "x" });
console.log("%O", { [odd]: [1, 2] });
const r = { z: 1 };
r[k] = 3;
r[odd] = 4;
console.log(r);
console.log({ r, s: "a string long enough to break the object across lines" });
console.log({ [odd]: 5, long: "a fairly long string value to push the object past eighty" });
console.log(new D());
console.log({ c: new C(), o: { [plain]: { [k]: true } } });
const r2 = { s: "a string long enough to break the object up" };
r2[open] = "o";
r2[paren] = "p";
console.log(r2);
console.log({ [open]: 1, [paren]: 2, s: "a string long enough to break the object up" });

// Descriptions holding `)` before `: `, a space or `, `.
for (const d of ["x): y", "a) b", "a), b", "Symbol(z): w"]) {
  const r = { first: [1, 2, 3], second: [4, 5, 6], third: [7, 8, 9] };
  r[Symbol(d)] = [10, 11, 12];
  console.log(r);
  console.log([r]);
}
