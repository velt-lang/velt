// The Node twin of tests/golden/std/json_replacer_depth.velt (the same program without its types).
class WJ {
  name = "w";
  kids = [];
  toJSON() {
    return { nm: this.name, kids: this.kids };
  }
}

function attempt(what, f) {
  try {
    console.log(what, f());
  } catch (e) {
    console.log(what, e.name);
  }
}

const wj = new WJ();
wj.kids.push(new WJ());
attempt("toJSON cycle", () =>
  JSON.stringify(wj, (k, v) => (k === "nm" ? { up: wj } : v)),
);
const plain = { name: "x" };
attempt("any chain", () =>
  JSON.stringify(plain, (k, v) =>
    k === "name" ? { name: "y", next: { name: "z" } } : v,
  ),
);
attempt("after", () => JSON.stringify({ a: 1 }));
