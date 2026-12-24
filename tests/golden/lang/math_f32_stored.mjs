// What math_f32_stored.velt prints, computed by Node: every value here is exact as an `f32`.
// node tests/golden/lang/math_f32_stored.mjs > tests/golden/lang/math_f32_stored.out
function arrays(x, n, xs, ns) {
  const mapped = xs.map((e) => Math.abs(e));
  mapped.push(n);
  mapped[0] = n * 3;
  let later = xs.map((e) => Math.ceil(e));
  later = ns;
  const filled = Array.from({ length: 2 }, () => Math.floor(x));
  filled[0] = n;
  const total = mapped.reduce((a, b) => a + b, 0);
  console.log(mapped, later, [Math.abs(x), ...ns], filled, total);
  console.log(xs.map((e) => Math.abs(e)).concat(ns));
}

function keyed(x, n) {
  const set = new Set([Math.floor(x)]);
  set.add(n);
  const map = new Map([["a", Math.abs(x)]]);
  map.set("b", n);
  const object = { a: Math.round(x), b: { c: Math.abs(x) } };
  object.a = n;
  object.b.c += n;
  console.log(set.has(n), set.size, map, object, { a: Math.trunc(x) }, n, n);
}

function called(x, n) {
  const later = async () => Math.abs(x);
  const get = () => Math.abs(x);
  let low = Math.floor(x);
  low = n;
  console.log(get(), Math.abs(x), low);
  later().then((v) => console.log(v));
}

arrays(1.5, 0.25, [1.5, -2.5], [0.25, 3]);
keyed(1.5, 0.25);
called(1.5, 0.25);
