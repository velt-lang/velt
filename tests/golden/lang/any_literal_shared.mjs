function counter() {
  let n = 0;
  const seen = [];
  return {
    inc: () => {
      n++;
      seen.push(n);
      return n;
    },
    seen: () => seen.join("-"),
  };
}

function shape(side) {
  const list = [`side${side}`];
  return { area: () => side * side, tags: () => list };
}

function take(a) {
  const p = a;
  return `${p.label}:${p.x}`;
}

function bump(t) {
  t[0] += 1;
}

function methods() {
  const c = counter();
  const d = c;
  const all = [c, d];
  c.inc();
  d.inc();
  for (const a of all) {
    a.inc();
  }
  console.log(c.seen(), d.seen(), all[0].seen());
}

function taken() {
  const label = "a longer label than fits inline in a string";
  const a = { x: 4, label };
  const b = a;
  const list = [a, b, a];
  console.log(take(a), take(b));
  const p = a;
  list.pop();
  console.log(p.x, p.label, take(b), list.length);
  console.log(JSON.stringify(a), JSON.stringify(list));
  console.log(take({ x: 9, label: "only" + label.length }));
  const one = { x: 5, label: label + "!" };
  const q = one;
  console.log(q.label, take(one));
}

function arrays() {
  const items = ["one"];
  const r = { items, name: "row" + items.length };
  const r2 = r;
  const rows = [r, r2];
  items.push("two");
  console.log(JSON.stringify(r), JSON.stringify(r2), JSON.stringify(rows));
}

function tuples() {
  const pair = [1, "p"];
  const h = { pair, name: "h" + pair[1] };
  const h2 = h;
  bump(pair);
  const q = h2;
  console.log(q.pair[0], h.pair[0], pair[0], JSON.stringify([h, h2]));
  bump(h.pair);
  console.log(q.pair[0], h2.pair[0], pair[0]);
}

function shapes() {
  const s = shape(3);
  const list = [s, s, shape(2)];
  s.tags().push("extra");
  console.log(list.map((v) => `${v.area()}:${v.tags().join("+")}`).join(" "));
  const u = { in: "held", name: "holds" + list.length };
  const v = u;
  console.log(u.name, v.in);
}

function nested(n) {
  let o = "core";
  for (let i = 0; i < n; i++) {
    o = { in: o, name: `level${i}` };
  }
  return o;
}

function kept() {
  const deep = nested(50);
  const m = new Map([
    ["k", deep],
    ["l", deep],
  ]);
  const f = () => m.get("l").name;
  m.delete("k");
  console.log(m.size, f());
  m.set("k", deep.in);
  m.set("k", deep);
  let total = 0;
  for (let i = 0; i < 20; i++) {
    let at = m.get("k");
    for (let j = 0; j < 50; j++) {
      const o = at;
      total += o.name.length;
      at = o.in;
    }
    total += at.length;
  }
  console.log(total, JSON.stringify(nested(2)));
  try {
    throw deep;
  } catch (e) {
    console.log(e.name);
  }
  const { in: part, name } = deep;
  console.log(name, part.name);
}

function maybe(i) {
  return i % 2 === 0 ? { x: i, label: `l${i}` } : null;
}

function nulls() {
  const xs = [0, 1, 2, 3].map((i) => maybe(i));
  const ys = xs.slice();
  console.log(xs.map((v) => (v ? take(v) : "none")).join(), ys.length);
  xs.reverse();
  ys.length = 1;
  console.log(take(xs[1]), take(ys[0]));
}

methods();
taken();
arrays();
tuples();
shapes();
kept();
nulls();
