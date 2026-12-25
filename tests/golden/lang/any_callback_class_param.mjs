// A function or method taking a class (`K: new () => L`) held as `any` changes nothing for other
// calls through `any`: what they throw is caught.
function thrower(x) {
  if (x > 5) {
    throw new Error("boom");
  }
  return x;
}
const ta = thrower;
try {
  ta(6);
} catch (e) {
  console.log("caught any", (e).message);
}
class L {
  v = 1;
  hi() {
    return "L" + this.v;
  }
}
class Reg {
  add(K) {
    return "added";
  }
}
const r = new Reg();
if (process.argv.length > 9) {
  console.log(r.add(L));
}
try {
  ta(7);
} catch (e) {
  console.log("again", (e).message);
}
