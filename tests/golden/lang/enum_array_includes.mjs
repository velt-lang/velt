// Node twin of enum_array_includes.velt.
var Num = /* @__PURE__ */ ((Num2) => {
  Num2[Num2["A"] = 0] = "A";
  Num2[Num2["B"] = 5] = "B";
  Num2[Num2["C"] = 6] = "C";
  return Num2;
})(Num || {});
var Str = /* @__PURE__ */ ((Str2) => {
  Str2["On"] = "on";
  Str2["Off"] = "off";
  return Str2;
})(Str || {});
function has(l, x) {
  return l.includes(x);
}
class Rights {
  constructor(allowed) {
    this.allowed = allowed;
  }
  allowed;
  may(n) {
    return this.allowed.includes(n);
  }
}
function main() {
  const x = 5 /* B */;
  const r1 = new Rights([5 /* B */]);
  console.log([0 /* A */, 5 /* B */].includes(x), [0 /* A */, 6 /* C */].includes(x));
  const l = ["on" /* On */];
  console.log(l.includes("on" /* On */), l.includes("off" /* Off */));
  console.log([0 /* A */, 5 /* B */, 0 /* A */].includes(0 /* A */, 1), [0 /* A */, 5 /* B */].includes(0 /* A */, 1), [5 /* B */].includes(5 /* B */, -1));
  console.log(has([6 /* C */], 6 /* C */), has([6 /* C */], 0 /* A */), has([], "on" /* On */));
  const opt = [0 /* A */, void 0];
  console.log(opt.includes(void 0), opt.includes(0 /* A */), opt.includes(6 /* C */));
  const nul = ["off" /* Off */, null];
  console.log(nul.includes(null), nul.includes("off" /* Off */), nul.includes("on" /* On */));
  const nums = [NaN, "a"];
  console.log(nums.includes(NaN), nums.includes("a"), nums.includes(1));
  const all = [r1, new Rights([])];
  console.log(all.includes(r1), all.includes(new Rights([])), has([{ n: 1 }], { n: 1 }));
  const r = new Rights([0 /* A */, 6 /* C */]);
  console.log(r.may(0 /* A */), r.may(5 /* B */), r.may(6 /* C */));
}
main();
