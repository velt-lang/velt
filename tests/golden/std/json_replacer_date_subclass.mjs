// The Node twin of tests/golden/std/json_replacer_date_subclass.velt.

class Iso extends Date {
  toISOString() {
    return "iso";
  }
}
class Five extends Date {
  valueOf() {
    return 5;
  }
}
class Nan extends Date {
  valueOf() {
    return NaN;
  }
}
const id = (k, x) => x;
console.log(JSON.stringify([1, new Date(0), new Iso(0)], id));
console.log(JSON.stringify({ d: new Iso(0) }, id));
console.log(JSON.stringify({ f: new Five(0), n: new Nan(0), i: new Iso(NaN), bad: new Date(NaN) }, id));
console.log(JSON.stringify([new Five(0), new Iso(0)], id, 1));
console.log(JSON.stringify({ d: new Iso(0) }, id));
const seen = [];
const spy = (k, x) => {
  seen.push(`${k}=${JSON.stringify(x)}`);
  return x;
};
console.log(JSON.stringify({ d: new Iso(0), f: new Five(0) }, spy), seen.join(" "));
