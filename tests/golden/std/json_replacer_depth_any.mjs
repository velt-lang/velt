// The Node twin of tests/golden/std/json_replacer_depth_any.velt (the same program without its
// types).
class WJ {
  name = "w";
  kids = [];
  toJSON() {
    return { nm: this.name, kids: this.kids };
  }
}

function chain(n) {
  let v = { end: true };
  for (let i = 0; i < n; i++) {
    v = { next: v };
  }
  return v;
}

function attempt(what, f) {
  try {
    console.log(what, f().length);
  } catch (e) {
    console.log(what, e.name);
  }
}

const wj = new WJ();
wj.kids.push(new WJ());
attempt("any toJSON cycle", () =>
  JSON.stringify(wj, (k, v) => (k === "nm" ? { up: wj } : v)),
);
attempt("this toJSON cycle", () =>
  JSON.stringify(wj, function (k, v) {
    return k === "nm" && this !== null ? { up: wj } : v;
  }),
);
let calls = 0;
function counted(k, v) {
  calls += k in this ? 1 : 0;
  return v;
}
attempt("this 3000", () => JSON.stringify(chain(3000), counted));
console.log(calls);
attempt("this 5000", () => JSON.stringify(chain(5000), counted));
attempt("after", () => JSON.stringify({ a: 1 }, counted));
