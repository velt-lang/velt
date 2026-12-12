// Node twin of record_proxy_reactive.velt.
const w = new WeakMap                             ();
const t = { x: 1 };
const reactive = new WeakMap             ();

function signal(o) {
  const e = reactive.get(o);
  if (e) {
    return e;
  }
  const p = new Proxy(o, {
    get(t, k) {
      return Reflect.get(t, k);
    },
    set(t, k, v) {
      const old = Reflect.get(t, k);
      if (Object.is(old, v)) {
        return true;
      }
      console.log("trigger", String(k));
      return Reflect.set(t, k, v);
    },
  });
  reactive.set(o, p);
  return p;
}

const s1 = signal(t);
const s2 = signal(t);
console.log(s1 === s2, s1 === t);
s1.x = 2;
s1.x = 2;
s2.y = 3;
console.log(t);
w.set(s1, 4);
console.log(w.get(s2));
Object.assign(s1, { x: 5, z: 6 });
console.log(JSON.stringify(t));
s1["$set"] = (v) => v;
console.log(typeof s1.$set, s1.$set(3));
delete s1.z;
console.log("z" in t, Object.keys(s1).join());
