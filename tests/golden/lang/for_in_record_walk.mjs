// Node twin of for_in_record_walk.velt.
function walk(label, r, f) {
  const seen = [];
  for (const k in r) {
    seen.push(k);
    f(k, r);
  }
  console.log(label, seen.join(","), JSON.stringify(r));
}

walk("plain", { a: 1, b: 2, c: 3 }, (k, r) => {});
walk("added", { a: 1, b: 2 }, (k, r) => {
  if (k == "a") r.z = 9;
});
walk("deleted ahead", { a: 1, b: 2, c: 3 }, (k, r) => {
  if (k == "a") delete r.b;
});
walk("deleted and added again", { a: 1, b: 2, c: 3 }, (k, r) => {
  if (k == "a") {
    delete r.b;
    r.b = 5;
  }
});
walk("current deleted and added again", { a: 1, b: 2 }, (k, r) => {
  if (k == "a") {
    delete r.a;
    r.a = 7;
  }
});
walk("assigned", { a: 1, b: 2 }, (k, r) => {
  r[k] = r[k] * 10;
});
walk("newest deleted", { a: 1, b: 2, c: 3 }, (k, r) => {
  if (k == "a") delete r.c;
});
walk("index keys", { b: 1, "2": 2, a: 3, "1": 4 }, (k, r) => {
  if (k == "1") {
    delete r.a;
    r.x = 1;
  }
});
walk("turns unordered", { b: 1, a: 2 }, (k, r) => {
  if (k == "b") r["0"] = 0;
});
walk("nulls", { a: null, b: 0, c: "" }, (k, r) => {
  if (k == "a") r.b = null;
});

const many = {};
for (let i = 0; i < 20; i++) many[`k${i}`] = i;
const kept = [];
for (const k in many) {
  kept.push(k);
  if (k == "k0") {
    for (let i = 1; i < 18; i++) delete many[`k${i}`];
    many.late = 1;
  }
}
console.log("compacted", kept.join(","), Object.keys(many).join(","));

const r = { a: 1, b: 2, c: 3 };
const pairs = [];
for (const k in r) {
  for (const j in r) pairs.push(k + j);
}
console.log("nested", pairs.join(","));
const labeled = [];
outer: for (const k in r) {
  for (const j in r) {
    if (j == "b") continue outer;
    if (k == "c") break outer;
    labeled.push(k + j);
  }
}
console.log("labels", labeled.join(","));

function firstOver(x, n) {
  for (const k in x) {
    if (x[k] > n) return k;
  }
  return "-";
}
console.log("return", firstOver(r, 1), firstOver(r, 5));

const fns = [];
for (const k in r) fns.push(() => k);
console.log("closures", fns.map((f) => f()).join(","));

let made = 0;
function make() {
  made++;
  return { x: 1, y: 2 };
}
const fromCall = [];
for (let k in make()) {
  k = k + "!";
  fromCall.push(k);
}
console.log("call", fromCall.join(","), made);
// Bodies that run no code of the program and delete nothing are walked live.
const live = { a: 1, b: 2, c: 3 };
const order = [];
for (const k in live) {
  order.push(k);
  if (k === "a") {
    live.z = 9;
    live["y"] = 8;
  }
  live[k] = live[k] * 10;
}
console.log("live added", order.join(","), JSON.stringify(live));

const holey = {};
for (let i = 0; i < 8; i++) holey[`h${i}`] = i;
for (let i = 0; i < 6; i++) delete holey[`h${i}`];
const hs = [];
for (const k in holey) {
  hs.push(k);
  if (k === "h6") {
    for (let i = 0; i < 40; i++) holey[`n${i}`] = i;
  }
}
console.log("live grown", hs.join(","), Object.keys(holey).length);

const props = { id: "a", "model:value": 1, onClick: 2 };
let needs = false;
for (const propKey in props) {
  if (propKey === "model" || propKey.startsWith("model:")) {
    needs = true;
    break;
  }
}
let hasProps = false;
for (const _k in props) {
  hasProps = true;
  break;
}
console.log("live break", needs, hasProps);

let swapped = { a: 1, b: 2 };
const sw = [];
for (const k in swapped) {
  sw.push(k);
  swapped = { x: 1, y: 2, z: 3 };
}
console.log("live reassigned", sw.join(","), Object.keys(swapped).join(","));

const idx = { b: 1, "2": 2, a: 3 };
const ix = [];
for (const k in idx) {
  ix.push(k);
  idx.x = ix.length;
}
console.log("live index keys", ix.join(","), JSON.stringify(idx));

const again = { a: 1, b: 2, c: 3 };
const ag = [];
for (const k in again) {
  ag.push(k);
  if (k === "a") {
    delete again.b;
    again.b = 5;
  }
}
console.log("inline deleted and added again", ag.join(","), JSON.stringify(again));

class Peek {
  r;
  constructor(r) {
    this.r = r;
  }
  get first() {
    delete this.r.b;
    this.r.b = 1;
    return 0;
  }
}
const viaGetter = { a: 1, b: 2, c: 3 };
const peek = new Peek(viaGetter);
const vg = [];
let total = 0;
for (const k in viaGetter) {
  vg.push(k);
  if (k === "a") total += peek.first;
}
console.log("getter deleted and added again", vg.join(","), total);
