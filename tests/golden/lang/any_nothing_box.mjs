// `null` and `undefined` as `any` / `unknown` share one box: comparisons, copies, containers,
// writes over them and moves out of them keep both what they are, and nothing is freed twice.

function kinds(v) {
  return [v === null, v === void 0, v == null, v == void 0, null === v, void 0 == v].map((b) => b ? "1" : "0").join("");
}
function notKinds(v) {
  return [v !== null, v !== void 0, v != null, void 0 !== v].map((b) => b ? "1" : "0").join("");
}
function nothing() {
}
function pass(v) {
  return v;
}
function same(a, b) {
  return a === b;
}
function orElse(v) {
  return v;
}
let calls = 0;
function counted(v) {
  calls++;
  return v;
}
function main() {
  const values = [null, void 0, 0, "", false, NaN, "null", {}, [], nothing];
  for (const v of values) {
    console.log(typeof v, kinds(v), notKinds(v));
  }
  console.log(counted(null) === null, void 0 === counted(1), calls);
  console.log(false, true);
  console.log(same(null, null), same(void 0, void 0), same(null, void 0));
  const set = /* @__PURE__ */ new Set([null, void 0, null, void 0]);
  const map = /* @__PURE__ */ new Map([[null, "n"], [void 0, "u"]]);
  console.log(set.size, map.get(null), map.get(void 0), map.get(0) === void 0);
  console.log([void 0, null].indexOf(null), Object.is(pass(null), pass(void 0)));
  const list = [];
  for (let i = 0; i < 1e3; i++) {
    const v = i % 3 === 0 ? null : i % 3 === 1 ? void 0 : i;
    list.push(pass(v), v);
  }
  const copy = [...list];
  let nulls = 0;
  let undefs = 0;
  for (let i = 0; i < list.length; i++) {
    if (copy[i] === null) nulls++;
    if (copy[i] === void 0) undefs++;
    list[i] = copy[i] == null ? i : null;
  }
  console.log(nulls, undefs, list.filter((v) => v === null).length);
  const held = { id: 1, value: null };
  console.log(held.value === null, held.other === void 0, JSON.stringify(held));
  held.value = void 0;
  held.other = null;
  const clone = { ...held };
  console.log(clone.value === void 0, clone.other === null, JSON.stringify(clone));
  const n = pass(null);
  const u = pass(void 0);
  const b = orElse(void 0);
  console.log(n, u, b, orElse(true), orElse(false) === false);
  const record = { a: null, b: void 0 };
  const spread = { ...record, c: record.a, d: record.missing };
  for (const key in spread) {
    console.log(key, spread[key] === null, spread[key] === void 0);
  }
  console.log(`${record.a} ${record.b}`, [null, void 0, pass(null)].length);
}
main();
