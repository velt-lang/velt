// The Node twin of record_result_view.velt.
class K {
  s = { c: "old" };
  get() {
    return this.s;
  }
  get now() {
    return this.s;
  }
  copy() {
    return { ...this.s };
  }
}

const shared = { c: "old" };
function r() {
  return shared;
}
function deep() {
  return r();
}
async function g() {
  return shared;
}
function id(x) {
  return x;
}
function pick(o) {
  shared["c"] = "in the call";
  return `${o === null ? "none" : o["c"]}`;
}
function made() {
  const out = {};
  out["c"] = "made";
  return out;
}

async function main() {
  const k = new K();
  const w = k.get();
  const n = k.now;
  const own = k.copy();
  k.s["c"] = "new";
  console.log(w["c"], n["c"], own["c"]);
  w["d"] = "by the wide name";
  console.log(k.s["d"], Object.keys(k.s).join(), Object.keys(own).join());

  const a = r();
  const b = deep();
  const c = await g();
  const m = { c: "old" };
  const d = id(m);
  shared["c"] = "new";
  m["c"] = "new";
  console.log(a["c"], b["c"], c["c"], d["c"]);
  console.log(pick(r()), pick(made()));

  const held = k.get();
  k.s["c"] = "newer";
  console.log(held["c"], w["c"]);

  delete w["d"];
  console.log(Object.keys(k.s).join());
}
main();
