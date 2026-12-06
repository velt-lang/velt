const R1 = { b: 1, a: 2 };

const R3 = { c: false, b: 5, a: 6 };

function rs() {
  calls++;
  return [R1, R3];
}

function w() {
  calls++;
  return { k: R3 };
}

function ws() {
  calls++;
  return [{ k: R3 }];
}

function showR(label, o) {
  console.log(label, Object.keys(o).join(","), JSON.stringify(o), calls);
}

let calls = 0;

function p(i) {
  return i % 2 == 0 ? { a: i, b: "e" + i } : { b: "o" + i, a: i };
}

let XS = [p(0), p(1)];

let ONE = p(3);

let GRID = [[p(0), p(1)], [p(2), p(3)]];

let TOP = { ...XS[1], a: 20 };

function pair() {
  calls++;
  return { x: p(0), y: p(1) };
}

function list() {
  calls++;
  return [p(0), p(1), p(2)];
}

function holder() {
  calls++;
  return { items: [p(4), p(5)] };
}

function maybe(i) {
  calls++;
  return i > 0 ? p(i) : undefined;
}

function at(i) {
  calls++;
  return i;
}

function show(label, o) {
  console.log(label, Object.keys(o).join(","), JSON.stringify(o), calls);
}

async function idx(i) {
  calls++;
  return i;
}

async function later() {
  show("module element at an await", { ...XS[await idx(1)], a: 30 });
}

function main() {
  show("module initializer", TOP);
  show("module element 0", { ...XS[0] });
  show("module element 1", { ...XS[1] });
  show("module binding", { ...ONE });
  show("module element, key after", { ...XS[1], a: 10 });
  show("module element at a call", { ...XS[at(1)] });
  show("call field", { ...pair().y });
  show("call field, key after", { ...pair().y, b: "k" });
  show("call element", { ...list()[1] });
  show("call element, then another", { ...list()[1], ...list()[0] });
  show("call field element", { ...holder().items[1] });
  show("non-null call", { ...maybe(1) });
  show("non-null call, key after", { ...maybe(3), a: 0 });
  show("module grid", { ...GRID[at(1)][at(1)] });
  let j = 1;
  show("module elements at j--", { ...XS[j--], ...XS[j--] });
  const m = new Map();
  m.set("k", [p(0), p(1)]);
  show("map get element", { ...m.get("k")[1] });
  showR("call element, optional key", { ...rs()[1] });
  showR("call field, optional key", { ...w().k });
  showR("call element field", { ...ws()[0].k });
  showR("two call elements", { ...rs()[0], ...rs()[1] });
  XS[0] = { b: "n", a: 7 };
  show("module element written", { ...XS[0] });
  console.log(calls);
  void later();
}
main();
