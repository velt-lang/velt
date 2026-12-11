// The Node twin of tests/golden/lang/typeof_getter_runs.velt; its .out is what Node 22 prints.
let n = 0;
class P {
  f = [1];
}
class G {
  pp = new P();
  get p() {
    n++;
    return this.pp;
  }
}
function mk() {
  n++;
  return new P();
}
const g = new G();
console.log(typeof g.p.f, n);
console.log(typeof mk().f, n);
console.log(typeof g.p.f === "object", n);
console.log(typeof mk().f !== "string", n);
console.log(typeof g.p, n);
