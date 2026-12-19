// The Node twin of tests/golden/lang/define_property_any_call.velt (the same program without its
// types).
const box = { n: 5 };
const held = box;
Object.defineProperty(box, "dispose", { value: () => held.n + 1 });
Object.defineProperty(box, "add", { value: (x) => held.n + x });
Object.defineProperty(box, "join", {
  value: (a, b, c) => `${a}${b}${c}`,
});
const f = held.dispose;
console.log(f());
console.log(held.add(2));
console.log(held.dispose());
console.log(held.join("x", "y", "z"));

class Counter {
  count = 0;
}
const c = new Counter();
const hc = c;
Object.defineProperty(c, "bump", {
  value: (by) => {
    c.count += by;
    return c.count;
  },
});
console.log(hc.bump(3), hc.bump(4), c.count);

const o = { k: 1 };
const ho = o;
Object.defineProperty(o, "toString", { value: () => "mine" });
console.log(ho.toString());

// A property that is not a function is still not one.
Object.defineProperty(o, "num", { value: 7 });
try {
  ho.num();
} catch (e) {
  console.log(e.message);
}
