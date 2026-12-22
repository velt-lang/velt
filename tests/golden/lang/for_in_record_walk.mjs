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
let order = "";
for (const k in live) {
  order += k + ",";
  if (k === "a") {
    live.z = 9;
    live["y"] = 8;
  }
  live[k] = live[k] * 10;
}
console.log("live added", order, JSON.stringify(live));

const holey = {};
for (let i = 0; i < 8; i++) holey[`h${i}`] = i;
for (let i = 0; i < 6; i++) delete holey[`h${i}`];
let hs = "";
for (const k in holey) {
  hs += `${k};`;
  if (k === "h6") {
    for (let i = 0; i < 40; i++) holey[`n${i}`] = i;
  }
}
console.log("live grown", hs, Object.keys(holey).length);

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
let sw = "";
for (const k in swapped) {
  sw += k;
  swapped = { x: 1, y: 2, z: 3 };
}
console.log("live reassigned", sw, JSON.stringify(swapped));

const idx = { b: 1, "2": 2, a: 3 };
let ix = "";
for (const k in idx) {
  ix += k;
  idx.x = ix.length;
}
console.log("live index keys", ix, JSON.stringify(idx));

const maybe = { b: 1, a: undefined, c: 3 };
let mk = "";
for (const k in maybe) {
  mk += k + (maybe[k] === undefined ? "?" : "");
  maybe[k] = undefined;
}
console.log("undefined values", mk, Object.keys(maybe).length);

// Bodies that may delete a key and add it again walk a list of the keys taken at the start.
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

let moved = { p: 1, q: 2 };
const mv = [];
for (const k in moved) {
  mv.push(k);
  moved = { other: 1 };
}
console.log("reassigned with a key list", mv.join(","), JSON.stringify(moved));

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

// A record converted from an `any` is a view of the object: its keyed reads and writes run the
// object's getters, setters and proxy traps, which may delete and add again a key of another
// record the loop walks.
const viewed = { a: 1, b: 2, c: 3 };
class G {
  get x() {
    delete viewed.c;
    viewed.c = 30;
    return 1;
  }
  set y(v) {
    delete viewed.c;
    viewed.c = 40;
  }
  y0 = 0;
}
const g = new G();
const view = g;
let vr = "";
for (const k in viewed) {
  vr += k;
  if (k == "a") {
    const t = view["x"];
  }
}
console.log("view getter", vr);
let vw = "";
for (const k in viewed) {
  vw += k;
  if (k == "a") view["y"] = 1;
}
console.log("view setter", vw);
const trapped = { a: 1, b: 2, c: 3 };
const px = new Proxy({ z: 1 }, {
  get(t, k) {
    delete trapped.a;
    trapped.a = 5;
    delete trapped.b;
    trapped.b = 6;
    return t[k];
  },
});
let pr = "";
for (const k in trapped) {
  pr += k;
  if (k == "a") {
    const z = px["z"];
  }
}
console.log("proxy get", pr);

// A loop over a property reads it once, though the property is a getter.
class Fresh {
  n = 0;
  get rec() {
    this.n++;
    const r = { a: 1, b: 2 };
    if (this.n > 1) r.late = 3;
    return r;
  }
}
const fresh = new Fresh();
let fr = "";
for (const k in fresh.rec) fr += k;
console.log("getter record read once", fr, fresh.n);
