// Shapes Node runs with a `Map`'s or a `Set`'s iterator that the arrays these methods returned
// also took (#3842): an iterator joined with an array or the other kind of iterator (`?.`, `??`,
// `?:`, an array literal), spread into `push`, given to `Promise.all` and the other combinators,
// ES2025's iterator helpers (lazy `map`, `filter`, `flatMap`, `take`, `drop`; `reduce`, `some`,
// `every`, `find`, `forEach`), and one held in an `any` that a loop leaves early (the rest stays).

function joins() {
  const m = new Map([["a", 1], ["b", 2]]);
  const s = new Set([5]);
  const arr = ["z"];
  const mm = new Map([["k", m]]);
  const b = m.size > 1;
  for (const v of m?.values() ?? []) { console.log("v", v); }
  console.log([...(m?.keys() ?? [])].join(","), Array.from(m?.keys() ?? []).join(","));
  for (const e of mm.get("k")?.entries() ?? []) { console.log("e", e[0], e[1]); }
  for (const k of b ? m.keys() : []) { console.log("k", k); }
  for (const k of b ? m.keys() : arr) { console.log("k2", k); }
  console.log([...(b ? m.values() : s.values())].join(","));
  for (const it of [m.keys(), m.keys()]) { console.log([...it].join("+")); }
}

function mixed() {
  const m = new Map([[1, 1], [2, 2]]);
  const s = new Set([7]);
  for (const it of [m.keys(), s.values()]) {
    console.log([...it].join("+"));
  }
  let x = m.size > 5 ? m.values() : null;
  for (const v of x ?? [9]) { console.log("x", v); }
}

function pushes() {
  const m = new Map([["a", 1], ["b", 2]]);
  const a = ["x"];
  a.push(...m.keys());
  console.log(a.join(","));
}

function helpers() {
  const m = new Map([["a", 1], ["b", 2], ["c", 3]]);
  console.log([...m.values().map((x) => x * 2)].join(","));
  console.log([...m.keys().filter((k) => k != "b")].join(","));
  console.log(m.values().reduce((t, x) => t + x, 0));
  console.log(m.values().some((x) => x > 2), m.values().every((x) => x > 0), m.values().find((x) => x > 1));
  m.values().forEach((x) => { console.log("f", x); });
  console.log([...m.keys().flatMap((k) => [k, k])].join(""));
}

function lazy() {
  const m = new Map([["a", 1], ["b", 2], ["c", 3], ["d", 4]]);
  const log = [];
  const h = m.values().map((x) => {
    log.push(`m${x}`);
    return x * 10;
  });
  console.log(log.join(","), h.next().value, log.join(","));
  m.set("e", 5);
  console.log([...h].join(","), log.join(","));
  console.log([...m.keys().drop(1).take(2)].join(","), m.values().find((x) => x > 9));
  console.log(m.keys().filter((k) => k > "b").map((k, i) => `${k}${i}`).toArray().join(","));
  console.log(String(m.keys().map((k) => k)), m.keys().take(1));
  console.log([...m.entries().flatMap((e) => [e[0], `${e[1]}`])].join(""));
}

function viaAny() {
  const m = new Map();
  for (let i = 1; i <= 10; i++) { m.set(i, i); }
  const it = m.values();
  let t = 0;
  for (const v of it) { t += v; if (v == 3) { break; } }
  for (const v of it) { t += 10 * (v); if (v == 5) { break; } }
  console.log(t);
  for (const v of it) { console.log("rest", v); }
  const m2 = new Map([[1, 1]]);
  const it2 = m2.keys();
  for (const k of it2) { if (k == 1) { m2.set(2, 2); } console.log("live", k); }
}

async function combinators() {
  const m = new Map([["a", Promise.resolve(1)], ["b", Promise.resolve(2)]]);
  const all = await Promise.all(m.values());
  const first = await Promise.race(m.values());
  console.log(all.join(","), first);
}

async function settled() {
  const m = new Map([["a", Promise.resolve(1)], ["b", Promise.reject(new Error("no"))]]);
  const settled = await Promise.allSettled(m.values());
  console.log(settled.map((r) => r.status).join(","));
  const one = await Promise.any(m.values());
  console.log(one);
  const ps = [Promise.resolve(4)];
  console.log((await Promise.all(ps)).join(","));
}

async function main() {
  joins();
  mixed();
  pushes();
  helpers();
  lazy();
  viaAny();
  await combinators();
  await settled();
}
main();
