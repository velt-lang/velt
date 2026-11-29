// Node twin of map_held_iterator_walk.velt.

const top = new Map([["a", 1], ["b", 2], ["c", 3]]);
const topIt = top.keys();
const seen= [];
for (const k of topIt) {
  seen.push(k);
}
console.log("top", seen.join(","), topIt.next().done);

function show(label, xs) {
  console.log(label, xs.join(","));
}

function keep(it) {
  return it;
}

function main() {
  const m = new Map([[1, "a"], [2, "b"], [3, "c"], [4, "d"]]);
  const out= [];

  const a = m.keys();
  a.next();
  for (const k of a) {
    out.push(`${k}`);
  }
  show("partly", out);

  out.length = 0;
  const b = m.values();
  for (const v of b) {
    out.push(v);
    const skipped = b.next();
    out.push(skipped.done ? "done" : `skip:${skipped.value}`);
  }
  show("next-inside", out);

  out.length = 0;
  const c = m.entries();
  let added = false;
  for (const [k, v] of c) {
    out.push(`${k}=${v}`);
    if (k === 2) {
      m.delete(3);
      if (!added) {
        m.set(9, "z");
        added = true;
      }
    }
  }
  show("written", out);
  console.log("after", c.next().done, m.size);

  out.length = 0;
  const d = m.keys();
  for (const k of d) {
    out.push(`${k}`);
    if (k === 2) {
      break;
    }
  }
  const rest = d.next();
  show("break", out);
  console.log("rest", rest.value, rest.done);

  out.length = 0;
  const e = m.keys();
  for (const k of e) {
    out.push(`${k}`);
    while (!e.next().done) {}
    m.set(100, "late");
  }
  show("finished-inside", out);
  console.log("e", e.next().done, m.has(100));

  out.length = 0;
  const f = m.keys();
  while (!f.next().done) {}
  m.set(200, "later");
  for (const k of f) {
    out.push(`${k}`);
  }
  show("exhausted", out);

  out.length = 0;
  const g = m.keys();
  const held = keep(g);
  for (const k of g) {
    out.push(`${k}`);
    if (out.length === 2) {
      break;
    }
  }
  show("escaped", out);
  console.log("held", held.next().value, held === g);

  out.length = 0;
  const h = m.values();
  {
    const m = new Map([[7, "other"]]);
    for (const v of h) {
      out.push(v);
    }
    out.push(`inner ${m.size}`);
  }
  show("shadowed", out);

  out.length = 0;
  const s = new Set(["x", "y", "z"]);
  const sv = s.values();
  sv.next();
  for (const x of sv) {
    out.push(x);
    if (x === "y") {
      s.add("w");
      s.delete("z");
    }
  }
  const se = s.entries();
  for (const [p, q] of se) {
    out.push(`${p}${q}`);
  }
  const sx = s.values();
  while (!sx.next().done) {}
  s.add("q");
  for (const x of sx) {
    out.push(`late ${x}`);
  }
  show("set", out);

  out.length = 0;
  const lab = m.keys();
  outer: for (const k of lab) {
    for (const j of [1, 2]) {
      if (k === 2 && j === 1) {
        continue outer;
      }
      out.push(`${k}.${j}`);
    }
  }
  show("labeled", out);

  out.length = 0;
  const cl = m.keys();
  const run = () => {
    for (const k of cl) {
      out.push(`${k}`);
    }
  };
  run();
  show("closure", out);
  console.log(cl.next().done);
}

main();
