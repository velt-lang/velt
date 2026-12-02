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
function main() {
  console.log(String(Symbol("a")));
  console.log(num(), str());
  hidden(1, 0, 3, 4);
}
main();
