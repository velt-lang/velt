// The Node twin of tests/golden/lang/proxy_trap_error_catch_type.velt; its .out is what Node 22 prints.
class Boom extends Error {}
const o = new Proxy({ f: (x) => x + 1 }, {
  get(t, k, r) {
    if (k === "g") {
      throw new Boom("get " + String(k));
    }
    return Reflect.get(t, k, r);
  },
});
try {
  o.g();
} catch (e) {
  console.log("caught", e.message);
}
try {
  o.missing();
} catch (e) {
  console.log("caught", e.message);
}
const arr = new Proxy([1, 2, 3], {
  get(t, k, r) {
    if (k === "five") {
      return 5;
    }
    if (k === "boom") {
      throw new Boom("get boom");
    }
    return Reflect.get(t, k, r);
  },
});
try {
  arr.five();
} catch (e) {
  console.log("five " + `${e}`);
}
try {
  arr.map(5);
} catch (e) {
  console.log("map " + `${e}`);
}
try {
  arr.boom();
} catch (e) {
  console.log("boom", e instanceof Boom);
}
