// The Node twin of tests/golden/lang/global_this_shadowed_global.velt (the same program without
// its types).
const Symbol = (d) => {
  console.log("make", d);
  return globalThis.Symbol(d);
};
function num() {
  const Number = (x) => 0;
  return globalThis.Number("42") + Number("1");
}
function str() {
  const String = 5;
  return globalThis.String(String);
}
function hidden(Map, Boolean, JSON, Math) {
  console.log(typeof globalThis.Map, typeof globalThis.JSON, typeof globalThis.Math, Map);
  console.log(globalThis.Boolean(Boolean), globalThis.JSON.stringify([JSON]), globalThis.Math.max(Math, 2));
}
function statics(Symbol, Number) {
  console.log(typeof globalThis.Symbol.iterator + Symbol, String(globalThis.Symbol.asyncIterator));
  console.log(String(globalThis.Symbol.for("k")), String(globalThis.Symbol.toPrimitive));
  console.log(globalThis.Number.MAX_SAFE_INTEGER + Number, globalThis.Number.isInteger(Number));
  console.log(globalThis.Number.EPSILON > 0, globalThis.Number.parseFloat("1.5") + Number);
}
function main() {
  console.log(String(Symbol("a")));
  console.log(num(), str());
  hidden(1, 0, 3, 4);
  statics(1, 2);
}
main();
