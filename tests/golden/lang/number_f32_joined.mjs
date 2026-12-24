// What number_f32_joined.velt prints, computed by Node: an `f32` is `Math.fround` of its value.
// node tests/golden/lang/number_f32_joined.mjs > tests/golden/lang/number_f32_joined.out
const pair = (a, b) => [a, b];

function arrays(f, n) {
  const xs = [f, 0.1, n];
  console.log(xs, xs[0] + xs[1], Math.max(...xs), [0.1, f, n][0] - 0.1, [f, null, n]);
  const rows = [[f, 1], [n, 2]];
  console.log(rows[0][0] + rows[1][0], [...[f], 0.1, n], [f].concat([n]), [f, 2].concat([n]));
  const as = [...[f, f]];
  as.push(...[f]);
  console.log(as, [f, "s", n].map((v) => (typeof v === "number" ? v + 1 : v)));
  console.log([f, 3].reduce((a, b) => a + b * n, 0), [f, n].map((v) => v * 2));
}

function containers(f, n, c) {
  const byName = new Map([["a", f], ["b", n]]);
  const names = new Map([[f, "x"], [n, "y"]]);
  console.log(byName, byName.get("a"), names.get(n), new Set([f, n]).size, pair(f, n), pair(n, f));
  const points = [{ x: f, y: 1 }, { x: n, y: 2 }];
  const one = c ? { x: f } : { x: n };
  const few = c ? [f] : [n];
  console.log(points[0].x + points[1].x, one.x + 1, few[0] + 1);
}

function variables(f, n) {
  let low = f;
  low = n;
  let sum = f;
  sum += n;
  sum *= 2;
  let late;
  late = f;
  late = n;
  const xs = [f];
  xs.push(n);
  xs[0] = n * 3;
  const o = { a: f, b: f };
  o.a = n;
  let kept = f;
  const set = (x) => {
    kept = x;
  };
  set(n + 1);
  let a = f;
  let b = n;
  [a, b] = [b, a];
  console.log(low, sum, late, xs, o, kept, a, b);
}

const firstOf = (xs) => xs[0];
const joined = (a, b) => [...a, ...b];
function readonlys(f, n) {
  const own = firstOf([f]);
  console.log(own, joined([f], [n]), joined([n], [f]));
}

const start = Math.fround(0.1);
let best = start;
const seen = [start];
function record(x) {
  if (x > best) best = x;
  seen.push(x);
}

arrays(start, 0.1);
containers(start, 0.1, true);
variables(start, 0.1);
readonlys(start, 0.1);
record(0.7);
console.log(best, seen);
