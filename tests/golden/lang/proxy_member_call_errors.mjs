// The Node twin of tests/golden/lang/proxy_member_call_errors.velt; its .out is what Node 22 prints.
class Boom extends Error {}
const target = [1, 2, 3];
const p = new Proxy(target, {
  set(t, k, v, r) {
    if (v === 99) {
      throw new Boom("set " + String(k));
    }
    return Reflect.set(t, k, v, r);
  },
});
console.log(p["push"](4), target.join(","));
try {
  p["push"](99);
} catch (e) {
  console.log("bracket", e instanceof Boom ? "Boom " + e.message : `${e}`);
}
try {
  p["map"]((x) => {
    throw new Boom("callback " + x);
  });
} catch (e) {
  console.log("bracket map callback", e instanceof Boom ? "Boom " + e.message : `${e}`);
}
try {
  p["map"](5);
} catch (e) {
  console.log("bracket map", `${e}`);
}
class Other extends Error {}
function inThrowsClause() {
  try {
    p.push(99);
  } catch (e) {
    console.log("throws clause", e instanceof Boom ? "Boom " + e.message : `${e}`);
  }
}
inThrowsClause();
const stored = (x) => {
  try {
    p.push(x);
  } catch (e) {
    console.log("stored callback", e instanceof Boom ? "Boom " + e.message : `${e}`);
  }
};
stored(99);
const o = new Proxy({ f: (x) => x + 1 }, {
  get(t, k, r) {
    if (k === "g") {
      throw new Boom("get " + String(k));
    }
    return Reflect.get(t, k, r);
  },
});
console.log(o.f(1));
try {
  o.g();
} catch (e) {
  console.log("get g", e instanceof Boom);
}
function callG(q) {
  return q.g();
}
try {
  callG(o);
} catch (e) {
  console.log("get g in caller", e instanceof Boom);
}
