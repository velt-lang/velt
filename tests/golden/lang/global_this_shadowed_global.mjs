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
class P {
  x = 1;
}
function objects(Object) {
  const o = { k: Object };
  const own = globalThis.Object.hasOwn(o, "k");
  console.log(own, globalThis.Object.isFrozen(o), globalThis.Object.is(Object, 3));
  const f = globalThis.Object.freeze({ q: Object });
  console.log(f.q, globalThis.Object.getPrototypeOf(new P()) === P.prototype);
  return Object;
}
function iterates(Symbol, Promise, Array) {
  const a = [10, 20];
  const r = a[globalThis.Symbol.iterator]().next();
  const m = new Map([["k", 5]]);
  const e = m[globalThis.Symbol.iterator]().next();
  console.log((r.done ? 0 : r.value) + Symbol, e.done ? "" : e.value[0]);
  console.log(globalThis.Array.isArray(a), globalThis.Array.from(a).length + Array);
  return Promise;
}
async function promises(Promise) {
  const all = await globalThis.Promise.all([globalThis.Promise.resolve(Promise)]);
  const one = await globalThis.Promise.reject(new Error("r")).catch(() => 7);
  console.log(all, one);
}
async function main() {
  console.log(String(Symbol("a")));
  console.log(num(), str());
  hidden(1, 0, 3, 4);
  statics(1, 2);
  console.log(objects(3), iterates(1, 2, 3));
  await promises(4);
}
main();
