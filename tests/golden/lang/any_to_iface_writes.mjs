// A field written through an interface an `any` was cast to, whose types differ from the object's
// (#5529): the write reaches the object's field, or its setter, with the value converted; what the
// setter throws is caught.
let v = 1;
const raw = {
  get value() {
    return v;
  },
  set value(x) {
    v = x;
  },
  label: "a",
  tag: 1,
  m(f) {
    return f();
  },
};
const s = raw;
s.value = 5;
s.label = "b";
s.tag = 9;
s.value += 2;
console.log(s.value, v, s.label, raw.label, s.tag, raw.tag);
let held = [1];
const n =
  {
    get items() {
      return held;
    },
    set items(x) {
      if (x.length === 0) {
        throw new Error("empty");
      }
      held = x;
    },
    m(f) {
      return f();
    },
  };
const next = [1, 2];
n.items = next;
console.log(held === next, n.items.length);
try {
  n.items = [];
} catch (e) {
  console.log((e).message);
}
