var Kind = /* @__PURE__ */ ((Kind2) => {
  Kind2["Text"] = "text";
  Kind2["Div"] = "div";
  return Kind2;
})(Kind || {});
var Num = /* @__PURE__ */ ((Num2) => {
  Num2[Num2["A"] = 0] = "A";
  Num2[Num2["B"] = 7] = "B";
  return Num2;
})(Num || {});
var Mixed = /* @__PURE__ */ ((Mixed2) => {
  Mixed2["X"] = "x";
  Mixed2["Y"] = "y";
  return Mixed2;
})(Mixed || {});
function txt(v, s, t, n) {
  return [v === s, s === v, v === t, t === v, v === "text", v === n, n === v, v === "text" /* Text */, "text" /* Text */ === v, v === 7 /* B */, v === "x" /* X */, v === "y" /* Y */, v === true, v === 7].map((b) => b ? "1" : "0").join("");
}
function main() {
  const tag = "text";
  const flag = true;
  const opt = ["text"][0];
  const un = ["text", 7][1];
  const vals = ["text" /* Text */, "div" /* Div */, 0 /* A */, 7 /* B */, "x" /* X */, "y" /* Y */, tag, flag, "text", 7, 3, "x", opt, un, BigInt(7), true];
  for (const v of vals) console.log(txt(v, "text", "text", 7));
  const u = "div" /* Div */;
  console.log(u === "div", "div" === u, u === "div" /* Div */, u !== "text" /* Text */);
  const big = BigInt(7);
  console.log(big === BigInt(7), big === 7, big === BigInt(7));
}
main();
