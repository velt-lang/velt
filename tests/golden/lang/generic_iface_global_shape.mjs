// The Node twin of tests/golden/lang/generic_iface_global_shape.velt (the same program
// without its types).
let stored = 1;

function make(get, set) {
  const obj = {
    get value() {
      return get();
    },
  };
  if (set) {
    Object.defineProperty(obj, "value", {
      get() {
        return get();
      },
      set(v) {
        set(v);
      },
    });
  }
  return obj;
}

const c = make(() => stored * 2, (v) => {
  stored = v;
});
let s = make(() => "s" + stored);
const p = new Proxy({ n: 1 }, {});

function read(r) {
  return r.value;
}

function show() {
  console.log(p.n);
  console.log(c.value, read(c));
  c.value = 5;
  console.log(stored, c.value, s.value);
  const local = c;
  console.log(local.value);
}

show();
const q = { value: 3 };
console.log(q.value, read(q));
const w = { value: "w" };
console.log(w.value);
s = make(() => "t");
console.log(s.value);
