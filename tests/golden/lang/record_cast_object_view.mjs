const r = {
  p: 1,
};
const o = r;
o.p = 5;
console.log(r.p, o.p, o === r, o === r);
r.p = 7;
o.s = 3;
o.p++;
o.s ??= 9;
console.log(r, o, r.s, "s" in r, Object.keys(o), JSON.stringify(o));
delete o.s;
r.z = "z";
console.log(r, o.s, "s" in o);
for (const k in o) {
  console.log(k);
}
const seen = new Map([[r, "the record"]]);
console.log(seen.get(o));
function scaled(flags) {
  const f = flags;
  f.scale = (f.scale ?? 0) + 1;
  return f.precision + ":" + f.scale;
}
const flags = {
  precision: 2,
  name: "a",
};
console.log(scaled(flags), scaled(flags), flags);
const items = {
  a: {
    n: 1,
  },
};
const some = items;
some.a.n = 5;
some.b = {
  n: 2,
};
console.log(items, some.a === items.a);
const lists = {
  xs: [1],
};
const list = lists;
list.xs.push(2);
list.xs = [...list.xs, 3];
console.log(lists, list.xs === lists.xs);
const fns = {
  inc: (x) => x + 1,
};
const calls = fns;
calls.inc = (x) => x + 5;
console.log(fns.inc(2), calls.inc(2));
const modes = {
  mode: "on",
};
const switched = modes;
if (switched.mode === "on") {
  switched.mode = "off";
}
console.log(modes);
const maybe = {
  p: null,
};
const kept = maybe;
kept.p = 4;
console.log(maybe);
function make() {
  const made = {
    p: 3,
  };
  const view = made;
  made.p = 4;
  return view;
}
const made = make();
const bump = () => {
  made.p *= 10;
};
bump();
async function later(f) {
  await null;
  f.p += 1;
}
await later(made);
await later(o);
console.log(made, r.p);
r.p = 100;
const { p, s = 2 } = r;
console.log(p, s, flags.precision);
