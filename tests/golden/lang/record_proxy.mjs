// Node twin of record_proxy.velt.
function props(d) {
  return new Proxy({}, {
    get(_t, key) {
      if (typeof key === "symbol") {
        return undefined;
      }
      return d[key];
    },
    has(_t, key) {
      if (typeof key === "symbol") {
        return false;
      }
      return Object.keys(d).includes(key);
    },
    ownKeys() {
      return Object.keys(d);
    },
    getOwnPropertyDescriptor(_t, key) {
      if (typeof key === "symbol") {
        return undefined;
      }
      if (!Object.keys(d).includes(key)) {
        return undefined;
      }
      return { value: d[key], enumerable: true, configurable: true, writable: false };
    },
  });
}

const p = props({ a: 1, b: "x", f: () => 3 });
const s = { ...p };
console.log(Object.keys(s), s.a, s["b"]);
const t = { ...p, c: 2 };
console.log(Object.keys(t), t.c);

function jsx(props) {
  const c = props ? { ...props } : {};
  delete c.a;
  return c;
}

console.log(Object.keys(jsx(p)), Object.keys(jsx(null)));

function m(a, b) {
  return { ...a, ...b };
}

console.log(Object.keys(m(p, { z: 1 })), Object.keys(m({ z: 1 }, p)));
console.log(JSON.stringify(p));
const av = p;
console.log(JSON.stringify(av), JSON.stringify({ v: av }));
const { a, ...rest } = p;
console.log(a, Object.keys(rest));
for (const [k, v] of Object.entries(p)) {
  console.log(k, typeof v);
}
for (const k in p) {
  console.log(k);
}
console.log("a" in p, Object.keys(p).sort((x, y) => x < y ? -1 : 1));
const q = props({ z: 1, y: 2 });
const xs = [p, q];
xs.sort((x, y) => Object.keys(x).length - Object.keys(y).length);
console.log(xs.map((x) => Object.keys(x).join()));
