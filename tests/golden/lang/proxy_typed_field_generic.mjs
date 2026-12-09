// Node twin of tests/golden/lang/proxy_typed_field_generic.velt.
class SigxError extends Error {}

let failing = "";

const state = new Proxy(
  { name: "a", count: 1 },
  {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  },
);

function gen(x) {
  return x.name;
}

function viaIface(x) {
  return x.name;
}

function twice(x) {
  // Two fields: either read may throw.
  return x.name + x.count;
}

function opt(x) {
  // A required field read through an optional one.
  return x.name ?? "none";
}

function optCount(x) {
  return x.count ?? -1;
}

function plain(x) {
  return x.name;
}

console.log(gen(state), viaIface(state), twice(state), plain(state));
console.log(gen({ name: "b" }), viaIface({ name: "c" }));
console.log(opt(state), optCount(state), opt({ name: "d" }));
for (const k of ["name", "count"]) {
  failing = k;
  try {
    console.log("gen", gen(state));
  } catch (e) {
    console.log("gen caught", e instanceof SigxError, e.message);
  }
  try {
    console.log("iface", viaIface(state));
  } catch (e) {
    console.log("iface caught", e instanceof SigxError, e.message);
  }
  try {
    console.log("twice", twice(state));
  } catch (e) {
    console.log("twice caught", e instanceof SigxError, e.message);
  }
  try {
    console.log("opt", opt(state), optCount(state));
  } catch (e) {
    console.log("opt caught", e instanceof SigxError, e.message);
  }
  try {
    console.log("plain", plain(state));
  } catch (e) {
    console.log("plain caught", e instanceof SigxError, e.message);
  }
}
