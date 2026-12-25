// A function in a named member of a record type (`{ f: (x: number) => number } & Record<string,
// unknown>`, an interface with an index signature) is called as it is read: `o.f(4)`, on a cast
// too. Its parameters type the arguments, and what it throws is caught.
const o = { f: (x) => x * 2, name: "o", extra: 1 };
console.log(o.f(4), o["f"](5), o.name.toUpperCase());
const r = { f: (x) => x + 1, name: "r" };
console.log((r).f(5));
function use(p) {
  return p.f(3);
}
console.log(use(o), use({ f: (x) => x, name: "l" }));
const i = { f: (x) => x + 10, h: () => "h" };
console.log(i.f(1), i.h(), i.h().length);
const f = o.f;
console.log(f(6));
const seen = [];
const g = {
  map: (x) => [x],
  on: (cb, times = 1) => {
    for (let k = 0; k < times; k++) {
      cb("c" + k);
    }
  },
  make: () => ({ v: 7 }),
};
console.log(g.map(3)[0], g.map("s").length, g.make().v);
g.on((s) => {
  seen.push(s);
});
g.on(
  (s) => {
    seen.push(s.toUpperCase());
  },
  2,
);
console.log(seen.join());
o.f = (x) => x * 100;
console.log(o.f(2));
const t = {
  fail: (m) => {
    throw new Error(m);
  },
};
try {
  t.fail("no");
} catch (e) {
  console.log((e).message);
}
async function main() {
  const a = { load: async () => "done" };
  console.log(await a.load());
}
main();
