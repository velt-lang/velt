// The Node twin of tests/golden/lang/inspect_symbol_key_brackets.velt (the same program without
// its types).
const k = Symbol("k");
const odd = Symbol("a\nb] it's \\");
const plain = Symbol("tag]x");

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
