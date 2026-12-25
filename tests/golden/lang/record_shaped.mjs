// Twin of record_shaped.velt.

function show(label, r) {
  console.log(label, JSON.stringify(r), Object.keys(r).join(","), Object.values(r).join(","));
}

function sum(r) {
  let n = 0;
  for (const k in r) {
    n += r[k] ?? 0;
  }
  return n;
}

function made(i) {
  return { id: i, twice: i * 2 };
}

function main() {
  const r = { a: 1, b: 2, c: 3 };
  console.log(r.a, r["b"], r.c, r.d, r["d"]);
  console.log("a" in r, "c" in r, "d" in r);
  r.b = 20;
  show("set", r);
  r.d = 4;
  show("add", r);
  r.a = 10;
  show("after", r);
  const s = { x: 1, y: 2, z: 3 };
  delete s.y;
  show("delete", s);
  s.y = 5;
  show("readd", s);
  const t = { p: 1, q: 2, r: 3 };
  const u = { ...t, q: 5, w: 6 };
  show("spread", u);
  show("source", t);
  const v = { p: 0, q: 0, r: 0 };
  Object.assign(v, t);
  show("assign", v);
  for (const k in t) {
    console.log("for-in", k, t[k]);
  }
  console.log(Object.entries(t).map(([k, n]) => `${k}=${n}`).join(" "));
  console.log(t);
  console.log(JSON.stringify({ outer: t }));
  const m = { a: 1, b: 2, c: 3 };
  for (const k in m) {
    if (k == "a") {
      m.z = 9;
    }
    console.log("walk", k);
  }
  show("walked", m);
  const w = { "data-x": "1", "has space": "2", toString: "3" };
  console.log(w["data-x"], w["has space"], w["toString"], Object.keys(w).join("|"));
  const n = { b: 1, "2": 2, a: 3, "1": 4 };
  console.log(Object.keys(n).join(","));
  const props = { id: 7, cls: "row", on: true, none: null };
  console.log(props.id, props.cls, props.on, props.none, props.missing);
  console.log(JSON.stringify(props), Object.keys(props).length);
  props.cls = "col";
  props.extra = [1, 2];
  console.log(JSON.stringify(props));
  const parsed = JSON.parse('{"id":1,"twice":2}');
  let total = sum(parsed);
  for (let i = 0; i < 5; i++) {
    total += sum(made(i));
  }
  console.log("total", total);
  const kept = [];
  for (let i = 0; i < 3; i++) {
    kept.push(made(i));
  }
  kept[1].extra = 1;
  console.log(kept.map((x) => JSON.stringify(x)).join(" "));
  const counts = { hits: 0, misses: 0, skips: 0 };
  const hit = () => {
    counts.hits = (counts.hits ?? 0) + 1;
  };
  hit();
  hit();
  show("counts", counts);
}

main();
