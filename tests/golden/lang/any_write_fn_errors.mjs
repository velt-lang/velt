// The Node twin of tests/golden/lang/any_write_fn_errors.velt (the same program without its types).
function attach(c, w) {
  c.ssr = w;
}
function deep(n) {
  if (n > 5) throw new Error("e" + n);
}
function boom(n) {
  if (n > 5) throw new RangeError("r" + n);
  return true;
}
class Base {
  #get = (n)=>false;
  field = (n)=>false;
  get acc() {
    return this.#get;
  }
  set acc(f) {
    this.#get = f;
  }
}
class Derived extends Base {
  x = 1;
}
function show(name, f) {
  try {
    console.log(name, f(1));
    console.log(name, f(9));
  } catch (e) {
    console.log(name, "caught " + e);
  }
}
function main() {
  const c = {
    name: "c"
  };
  attach(c, (p, w)=>{
    deep(p.n);
    return true;
  });
  show("attached", (n)=>c.ssr({
      n
    }, 1));
  attach(c, (p, w)=>p.n > 5);
  show("quiet", (n)=>c.ssr({
      n
    }, 1));
  const f = boom;
  const d = new Derived();
  const a = d;
  a.acc = f;
  a.field = f;
  show("setter", (n)=>d.acc(n));
  show("field", d.field);
  const box = {
    v: 1,
    cb: (x)=>false
  };
  const ab = box;
  ab.cb = f;
  show("generic", (n)=>box.cb(n));
  console.log(ab.cb === f, a.field === f);
  const tag = "t" + d.x;
  ab.cb = (n)=>{
    if (n > 2) throw new Error(tag);
    return true;
  };
  show("closure", (n)=>box.cb(n));
  ab.cb = (n, more)=>more === undefined && n > 5;
  show("wider", (n)=>box.cb(n));
  const dp = {
    inner: {
      cb: null
    }
  };
  const ad = dp;
  ad.inner.cb = f;
  show("nested", (n)=>dp.inner.cb(n));
  const m = {
    u: ()=>{}
  };
  const am = m;
  am.v = f;
  const v = m.v;
  if (typeof v === "function") show("union", v);
  am.v = "s";
  console.log(m.v === "s");
  am.u = ()=>{
    throw new TypeError("void");
  };
  try {
    m.u();
  } catch (e) {
    console.log("caught " + e);
  }
  const rec = {};
  const list = [
    (n)=>n > 0
  ];
  const ar = rec;
  const al = list;
  const at = 0;
  ar["x"] = f;
  al[at] = f;
  show("record", rec["x"]);
  show("element", list[0]);
}
main();
