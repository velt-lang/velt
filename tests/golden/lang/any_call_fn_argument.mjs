// The Node twin of tests/golden/lang/any_call_fn_argument.velt (the same program without its types).
class First extends Error {
}
class Second extends Error {
}
function one(n) {
  if (n > 5) throw new First("one");
  return n;
}
function two(n) {
  if (n > 5) throw new Second("two");
  return n * 2;
}
function runs(cb, k) {
  try {
    return "ok " + cb(k);
  } catch (e) {
    return `${e instanceof First} ${e instanceof Second}`;
  }
}
class Emitter {
  cb = null;
  on(f) {
    this.cb = f;
  }
}
function main() {
  const r = runs;
  const e = new Emitter();
  const a = e;
  const fs = [
    one,
    two
  ];
  for (const f of fs){
    console.log(r(f, 1), r(f, 9));
    a.on(f);
    console.log(e.cb(3));
    try {
      e.cb(9);
    } catch (x) {
      console.log(x instanceof First, x instanceof Second);
    }
  }
}
main();
