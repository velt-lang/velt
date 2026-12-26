// A function that calls an interface's method without its optional parameter is checked early,
// for its result: in a field's value, a static field, in an array.
class Longer {
  constructor(min) {
    this.min = min;
  }
  test(s, from) {
    return s.length - (from ?? 0) > this.min;
  }
  label(prefix, end) {
    return (prefix ?? "longer than ") + this.min + (end ?? ".");
  }
}

const long = new Longer(2);
const matches = (m, s) => m.test(s);
const shown = (m) => (m.test("abc") ? m.label() : m.label("only "));
const found = (p, s) => p.test(s);
const firstOf = (m, xs) => xs.find((x) => m.test(x));

class Report {
  static all = shown(long);
  ok = matches(long, "abc");
  no = matches(long, "a");
  hit = found(/b/, "abc");
  first = firstOf(long, ["a", "abcd"]);
  later = [shown(new Longer(9)), long.label()];
}

const r = new Report();
console.log(Report.all, r.ok, r.no, r.hit, r.first, r.later.join());
