// What math_f32_calls.velt prints, computed by Node: an `f32` is `Math.fround` of its value.
// node tests/golden/lang/math_f32_calls.mjs > tests/golden/lang/math_f32_calls.out
const r = Math.fround;
const tenth = r(0.1);

function singles(f, g, c, o) {
  [f, g] = [r(f), r(g)];
  if (o !== undefined) o = r(o);
  const missing = r(Math.exp(o ?? tenth));
  const present = r(Math.exp(r((o ?? f) + g)));
  const nested = r(Math.sqrt(r(Math.exp(f))));
  const branches = [r(Math.exp(c ? f : 1.5)), r(Math.exp(!c ? f : tenth))];
  console.log(r(Math.sqrt(r(f * g))), f, nested, r(Math.sqrt(f)), ...branches, missing, present, r(Math.log(f)));
}

function several(f, g, xs, pair) {
  [f, g, xs, pair] = [r(f), r(g), xs.map(r), pair.map(r)];
  const many = r(Math.max(f, 17.1, g));
  const six = r(Math.hypot(f, g, f, g, tenth, f));
  console.log(
    r(Math.max(0, Math.min(f, 0.7))), r(Math.max(1, f, g)), r(Math.min(f, 1 / 3)), f, many,
    r(Math.pow(f, tenth)), r(Math.atan2(1, f)), r(Math.hypot(f, tenth)), six,
  );
  const both = Math.max(...pair, ...xs, r(g * 2));
  console.log(Math.max(...xs), tenth, Math.max(...pair), both, r(Math.hypot(...xs, tenth)), -Infinity);
}

function numbers(f, n, i, xs, pair) {
  [f, xs, pair] = [r(f), xs.map(r), [r(pair[0]), pair[1]]];
  console.log(Math.min(f, n), Math.sqrt(f), Math.sqrt(f), Math.max(f, i));
  console.log(Math.max(n, xs[0]), Math.max(...pair), Math.hypot(...pair, ...xs));
  console.log(Math.exp(f), Math.exp(f), Math.sqrt(i));
  console.log([...xs, n, ...xs]);
}

function values(xs, a) {
  xs = xs.map(r);
  console.log(xs.map((x) => r(Math.sqrt(x))), Math.sqrt(xs[1]), Math.sqrt(a), Math.max(...xs));
  const sum = xs.reduce((s, x) => s + r(Math.sqrt(x)), 0);
  console.log(Math.max(...xs), sum, Math.max(...xs), "number", `${r(Math.cbrt(xs[1]))}`);
}

function constants(f, xs) {
  [f, xs] = [r(f), xs.map(r)];
  const bitwise = [Math.max(f, ~5), Math.max(f, 1 << 3), Math.max(f, 10 | 0), r(Math.pow(f, 5 >> 1))];
  const arithmetic = [3, 8, 20, Infinity];
  const third = r(Math.hypot(...xs, r(-(1 / 3))));
  console.log(bitwise, arithmetic, Math.max(f, ...xs, 1 << 5), third, r(Math.exp(9 >> 2)), 4);
}

singles(1.3, 2.7, false, undefined);
singles(1.3, 2.7, true, 0.3);
several(1.3, 2.7, [1.5, 0.3, 7.7], [4.4, 0.2]);
numbers(1.3, 0.7, 9, [1.5, 0.3, 7.7], [4.4, 5.1]);
values([1.5, 2.3, 7.1], 2.3);
constants(1.3, [0.1, 7.7]);
console.log(3, 8, "abcde");
