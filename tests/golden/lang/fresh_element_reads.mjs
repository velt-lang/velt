function pairs(n) {
  const all = [];
  for (let i = 0; i < 9; i++)
    all.push([n + i, n + 10 + i]);
  return all;
}
function points(n) {
  const all = [];
  for (let i = 0; i < 9; i++)
    all.push({ x: n + i, y: n + 10 + i });
  return all;
}
function flags(ok) {
  const all = [];
  for (let i = 0; i < 9; i++)
    all.push({ ok, at: i });
  return all;
}
const bools = (ok) => flags(ok).map((f) => f.ok);
const box = (n) => ({
  ps: pairs(n),
  o: { x: n, y: n + 1 },
  nested: pairs(n).map((p) => [p, n]),
});
class Maker {
  last = [];
  get two() { return pairs(2); }
  make(n) { return points(n); }
}
async function later(n) { await null; return pairs(n); }
async function laterBox(n) { return { o: { x: n, y: n + 1 } }; }
function* gen() { const [a, b] = pairs(21)[2]; yield [b, a]; }
const [topA, topB] = pairs(1)[0];
const { x: topX, y: topY } = points(1)[8];
console.log("module", topA, topB, topX, topY);
function declared() {
  const [a, b] = pairs(1)[0];
  const { x, y } = points(3)[0];
  const [c] = box(5).ps[0];
  const { o: { y: d } } = box(6);
  const [[e, f], g] = box(7).nested[0];
  const [h, i] = new Maker().two[0];
  const { x: j, y: k } = new Maker().make(4)[0];
  console.log("declared", a, b, x, y, c, d, e, f, g, h, i, j, k);
  const [l = 1, m = 2] = pairs(16)[0];
  const { x: n, ...rest } = points(28)[0];
  const [o, ...more] = pairs(29)[0];
  const [p, q] = pairs(40).at(1) ?? [0, 0];
  const [r, s] = pairs(1).slice(2).filter((v) => v[0] > 4)[0];
  console.log("rests", l, m, n, rest.y, o, more[0], p, q, r, s);
}
function assigned() {
  let a = 0;
  let b = 0;
  [a, b] = pairs(19)[0];
  console.log("assigned", a, b);
  ({ x: a, y: b } = points(20)[0]);
  const t = { a: 0, u: [0, 0] };
  [t.a, t.u[1]] = pairs(22)[0];
  console.log(a, b, t.a, t.u.join());
}
const taken = ([a, b], { x, y }) => [a, b, x, y].join();
function byDefault([a, b] = pairs(3)[0], { x, y } = points(4)[0]) {
  return [a, b, x, y].join();
}
function loops() {
  const out = [];
  for (let [i, j] = pairs(12)[0]; i < 14; i++)
    out.push(i + ":" + j);
  for (let k = 0; k < 3; k++) {
    const [a, b] = pairs(k)[k];
    out.push(a + "/" + b);
  }
  for (const [a, b] of gen())
    out.push(a + "-" + b);
  console.log("loops", out.join(" "), taken(pairs(1)[0], points(2)[0]), byDefault());
}
function conditions(on) {
  const out = [];
  if (flags(on)[0].ok)
    out.push("if");
  else
    out.push("else");
  if (bools(on)[0])
    out.push("array");
  let n = 0;
  while (flags(n < 3)[0].ok)
    n++;
  let m = 0;
  do {
    m++;
  } while (bools(m < 3)[0]);
  let k = 0;
  for (; flags(k < 4)[0].ok;)
    k++;
  out.push(String(n), String(m), String(k), flags(on)[0].ok ? "yes" : "no");
  if ((on && flags(on)[0].ok) || !flags(true)[0].ok)
    out.push("both");
  if (points(on ? 0 : 1)[0].x)
    out.push("truthy");
  switch (points(on ? 0 : 1)[0].x) {
    case 0:
      out.push("zero");
      break;
    default: out.push("other");
  }
  console.log("conditions", out.join(" "));
}
async function awaited() {
  const [a, b] = (await later(9))[4];
  const { o: { x, y } } = await laterBox(10);
  const { x: c, y: d } = (await laterBox(11)).o;
  let e = 0;
  [e] = (await later(12))[1];
  if ((await later(0))[0][0] === 0)
    e++;
  console.log("awaited", a, b, x, y, c, d, e);
}
declared();
assigned();
loops();
conditions(true);
conditions(false);
awaited();
