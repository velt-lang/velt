// Twin of record_shaped_spread.velt (Node 22).

function show(label, r) {
  const walked = [];
  for (const k in r) {
    walked.push(k);
  }
  console.log(
    label,
    JSON.stringify(r),
    Object.keys(r).join(","),
    walked.join(","),
    Object.values(r).length,
    "b" in r,
  );
}

// Only operations that go through the shape (no JSON, no values): the record stays shaped.
function peek(label, r) {
  const walked = [];
  for (const k in r) {
    walked.push(k + "=" + String(r[k]));
  }
  console.log(label, Object.keys(r).join(","), walked.join(" "), "b" in r, String(r.b));
}

function props(i) {
  return { a: i, b: "row", c: i % 2 == 0, children: ["x", i], key: "k" + i };
}

function drop(r, k) {
  delete r[k];
}

function split(p, log) {
  const { children, key, ...rest } = p;
  if (log) {
    console.log("split", String(children), key);
  }
  return { ...rest };
}

function component(p, log) {
  const copy = { ...p };
  if (!("children" in copy)) {
    copy.children = undefined;
  }
  return split(copy, log);
}

function main() {
  const p = props(1);
  const q = { ...p };
  q.a = 10;
  p.b = "changed";
  show("p", p);
  show("q", q);

  const r = props(2);
  drop(r, "b");
  show("deleted b", r);
  drop(r, "b");
  drop(r, "zzz");
  show("deleted again", r);
  r.b = "back";
  show("re-added b", r);

  const s = props(3);
  drop(s, "a");
  const t = { ...s };
  show("spread of deleted", t);
  t.a = 1;
  show("re-added a in copy", t);
  show("source after", s);

  const u = props(4);
  const v = { ...u, b: "over", extra: 1 };
  show("spread and keys", v);
  const w = { first: 0, ...u };
  show("into non-empty", w);

  show("component", component(props(5), true));
  const noKids = props(6);
  drop(noKids, "children");
  show("component without children", component(noKids, true));

  const deep = { ...{ ...{ ...props(7) } } };
  show("three deep", deep);
  const { a, ...r1 } = props(8);
  const { c, ...r2 } = r1;
  console.log("rest of rest", a, c);
  show("r2", r2);

  let total = 0;
  for (let i = 0; i < 300; i++) {
    const out = component(props(i), false);
    total += out.a;
    if (i % 100 == 0) {
      show("loop " + i, out);
    }
  }
  console.log("total", total);

  const e = props(9);
  drop(e, "a");
  drop(e, "b");
  drop(e, "c");
  drop(e, "children");
  drop(e, "key");
  show("all deleted", e);
  e.z = 1;
  show("then a new key", e);

  const g = props(11);
  drop(g, "b");
  peek("peek deleted", g);
  g.b = "again";
  peek("peek re-added", g);
  const h = { ...g };
  drop(h, "a");
  peek("peek copy", h);
  h.a = "a again";
  h.c = "written";
  peek("peek copy re-added", h);
  peek("peek source", g);
  const { children: _ch, ...hr } = props(12);
  peek("peek rest", hr);
  hr.children = 1;
  peek("peek rest re-added", hr);
  show("shown after", hr);

  const m1 = props(13);
  drop(m1, "c");
  const m2 = props(14);
  drop(m2, "a");
  m2.extra = "e";
  const both = { ...m1, ...m2 };
  peek("two spreads", both);
  show("two spreads shown", both);

  // A walk of a record whose shape is its own (made by a delete), while the body turns it into
  // a map: the keys it had at the start, none added.
  const fw = props(15);
  drop(fw, "a");
  const seen = [];
  for (const k in fw) {
    seen.push(k);
    fw["n" + k] = 1;
  }
  console.log("walk while unshaped", seen.join(","), Object.keys(fw).length);
  const own = props(16);
  drop(own, "a");
  const cp = { ...own };
  drop(cp, "b");
  const cp2 = { ...cp };
  drop(cp2, "c");
  drop(cp, "key");
  peek("copies of own shapes", cp);
  peek("and their copy", cp2);
  peek("and the source", own);

  const f = props(10);
  for (const k of Object.keys(f)) {
    if (k != "b") {
      delete f[k];
    }
  }
  show("deleted in a loop", f);
  console.log(f);
}

main();
