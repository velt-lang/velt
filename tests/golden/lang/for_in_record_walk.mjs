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
