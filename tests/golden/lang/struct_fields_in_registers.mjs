// The same as struct_fields_in_registers.velt, with plain objects: a struct is compared and looked
// up by its fields, and a field of a narrower type is rounded where it is written.
const f32 = Math.fround;
const vec = (x, y, z) => ({ x: f32(x), y: f32(y), z: f32(z) });
const add = (a, b) => vec(a.x + b.x, a.y + b.y, a.z + b.z);
const scale = (a, k) => vec(a.x * k, a.y * k, a.z * k);
const dot = (a, o) => f32(f32(f32(a.x * o.x) + f32(a.y * o.y)) + f32(a.z * o.z));
const text = (v) => `(${v.x}, ${v.y}, ${v.z})`;
const same = (a, b) => Object.keys(a).every((k) => a[k] === b[k]);

function fall(steps) {
  let p = vec(0, 1, 2);
  let v = vec(0.5, 0, -0.25);
  for (let i = 0; i < steps; i++) {
    v = { ...v, y: f32(v.y - 0.5) };
    p = add(p, scale(v, 0.5));
    if (p.y < 0) {
      p = { ...p, y: -p.y };
      v = { ...scale(v, 0.5), y: f32(-v.y * 0.5) };
    }
  }
  return p;
}

const other = (p) => ({ r: p.g, g: p.r, b: -p.b, on: !p.on });
const turn = (p) => ({ a: p.c, b: -p.b, c: p.a });
const next = (m) => ({ id: m.id + 1, w: f32(m.w * 2), big: m.big / 4 });
const flip = (f) => (f.ok ? { ok: false, v: -f.v } : { ...f, ok: true });
const wide = (i) => ({ lo: -i.lo, hi: i.hi / 2n });
const rotate = (f) => ({ a: f.b, b: f.c, c: f.d, d: f.a });

function shift(s, by) {
  const { at, on } = s;
  return { at: { from: at.from + by, to: at.to + by }, on: { ...on, to: on.to + by } };
}

function pick(n) {
  let s;
  if (n > 0) {
    s = { from: n, to: n * 2 };
  } else if (n == 0) {
    s = { from: -1, to: 1 };
  } else {
    const less = pick(-n);
    s = { from: less.to, to: less.from };
  }
  return s;
}

function checked(s) {
  if (s.from > s.to) {
    throw new Error(`${s.from} is after ${s.to}`);
  }
  return { ...s, to: s.to + 1 };
}

function lengths(spans) {
  let last = { from: 0, to: 0 };
  let sum = 0;
  for (const s of spans) {
    let best = last;
    try {
      best = checked(s);
      last = best;
    } catch (e) {
      sum += 1000;
    }
    sum += best.to - best.from;
  }
  return sum;
}

function main() {
  console.log(text(fall(0)), text(fall(1)), text(fall(9)));
  const a = vec(1, 2, 3);
  let b = scale(a, 2);
  let c = add(a, b);
  [b, c] = [c, b];
  console.log(text(b), text(c), dot(a, b), same(a, scale(b, 1)), same(b, add(c, a)));

  const p = other({ r: 255, g: 7, b: -128 + 1, on: true });
  console.log(p.r, p.g, p.b, p.on, other(p).b);
  const t = turn(turn({ a: 65535, b: -32767, c: 1 }));
  console.log(t.a, t.b, t.c, turn(t).b);
  const m = next(next({ id: 2147483645, w: 0.75, big: -8 }));
  console.log(m.id, m.w, m.big);
  const f = flip({ ok: true, v: 0 });
  console.log(f.ok, Object.is(f.v, -0), flip(f).ok, flip({ ok: true, v: NaN }).v);
  const i = wide({ lo: 9007199254740993n, hi: 18446744073709551615n });
  console.log(`${i.lo} ${i.hi}`);
  let r = { a: 1, b: 2, c: 3, d: 4 };
  for (let k = 0; k < 5; k++) {
    r = rotate(r);
  }
  console.log(r.a, r.b, r.c, r.d);
  const g = shift({ at: { from: 1, to: 2 }, on: { from: 3, to: 4 } }, 10);
  console.log(g.at.from, g.at.to, g.on.from, g.on.to);

  for (const n of [3, 0, -5]) {
    const s = pick(n);
    console.log(s.from, s.to);
  }
  console.log(lengths([{ from: 1, to: 4 }, { from: 9, to: 2 }, { from: 5, to: 5 }]));

  let held = { from: 0, to: 0 };
  const grow = (by) => {
    held = { from: held.from - by, to: held.to + by };
  };
  grow(1);
  grow(4);
  const key = (s) => `${s.from},${s.to}`;
  const seen = new Map([[key(pick(2)), "two"], [key(held), "held"]]);
  console.log(held.from, held.to, seen.get("-5,5"), seen.get("2,4"));
}

main();
