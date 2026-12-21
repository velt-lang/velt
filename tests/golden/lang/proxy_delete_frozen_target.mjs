// Node twin of tests/golden/lang/proxy_delete_frozen_target.velt.
const t = { a: 1 };
Object.freeze(t);
const p = new Proxy(t, {});
const q = new Proxy(p, {});
for (const v of [p, q]) {
  try {
    delete v.a;
    console.log("deleted");
  } catch (e) {
    console.log(e instanceof TypeError, e.message);
  }
}
console.log(Reflect.deleteProperty(p, "a"), delete p.zz);
