// Twin of record_shaped_view.velt.

function describe(label, r) {
  console.log(label, JSON.stringify(r), Object.keys(r).join(","), "a" in r, r.a);
}

function main() {
  const src = { x: 1, y: 2 };
  const view = src;
  view.x = 10;
  console.log(src.x, view.y, Object.keys(view).join(","));
  const lit = { a: 1, b: "two", c: true };
  describe("lit", lit);
  lit.b = "deux";
  describe("set", lit);
  const held = lit;
  console.log(held.a, held.b, JSON.stringify(held));
  const back = held;
  back.d = 4;
  describe("back", back);
  describe("lit after", lit);
  console.log(back === lit);
  const outer = { inner: view, n: 1, m: 2 };
  console.log(JSON.stringify(outer));
  const nest = { a: { a: 5, b: 6, c: 7 }, b: 1, c: 2 };
  const nv = nest.a;
  nv.a = 6;
  console.log(JSON.stringify(nest));
  const mixed = { ...lit, ...view };
  describe("mixed", mixed);
  delete lit.a;
  describe("deleted", lit);
}

main();
