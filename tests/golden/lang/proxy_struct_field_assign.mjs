// Node twin of proxy_struct_field_assign.velt (structs as plain objects).

class C {
  e = { key: "k", value: 0 };
}
class Holder {
  p = { a: { key: "a", value: 1 }, n: 2 };
  maybe;
}

const w = 7;

function untyped() {
  const log = [];
  const c = new Proxy(new C(), {
    get(t, k, r) {
      log.push(`get ${String(k)}`);
      return Reflect.get(t, k, r);
    },
    set(t, k, v, r) {
      log.push(`set ${String(k)}`);
      return Reflect.set(t, k, v, r);
    },
  });
  c.e = { ...c.e, value: w };
  console.log("untyped spread", c.e.value, log.join(","));
  log.length = 0;
  c.e = { key: "z", value: 3 };
  console.log("untyped literal", c.e.key, c.e.value, log.join(","));
}

function typed() {
  const log = [];
  const c = new Proxy(new C(), {
    get(t, k, r) {
      log.push(`get ${String(k)}`);
      return Reflect.get(t, k, r);
    },
    set(t, k, v, r) {
      log.push(`set ${String(k)}`);
      return Reflect.set(t, k, v, r);
    },
  });
  c.e = { ...c.e, value: 9 };
  console.log("typed spread", c.e.value, log.join(","));
  log.length = 0;
  const x = c.e;
  c.e = { ...x, value: w };
  console.log("typed via local", c.e.value, log.join(","));
}

function trapConverts() {
  const c = new Proxy(new C(), {
    set(t, k, v, r) {
      const x = v;
      console.log("trap got", x.key, x.value);
      t.e = x;
      return true;
    },
  });
  c.e = { key: "y", value: w };
  console.log("after", c.e.key, c.e.value);
}

function nested() {
  const log = [];
  const h = new Proxy(new Holder(), {
    set(t, k, v, r) {
      log.push(`set ${String(k)}`);
      return Reflect.set(t, k, v, r);
    },
  });
  h.p = { ...h.p, a: { ...h.p.a, value: 5 } };
  console.log("nested", h.p.a.key, h.p.a.value, h.p.n, log.join(","));
  h.maybe = { key: "m", value: 6 };
  console.log("optional", h.maybe?.key, h.maybe?.value, log.join(","));
}

function noProxy() {
  const a = { key: "q", value: 4 };
  const e = a;
  console.log("any as struct", e.key, e.value);
  const xs = [{ key: "r", value: 8 }];
  const f = xs[0];
  console.log("element as struct", f.key, f.value);
  const g = JSON.parse('{"key":"s","value":11}');
  console.log("parsed as struct", g.key, g.value);
}

untyped();
typed();
trapConverts();
nested();
noProxy();
