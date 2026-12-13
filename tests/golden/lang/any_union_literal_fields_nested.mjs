// The Node twin of tests/golden/lang/any_union_literal_fields_nested.velt (the same program
// without its types).
function held(v) {
  return v;
}

function seam(v) {
  return v;
}

function show(i) {
  return i.t === "x" ? `x${i.n}` : `y${i.s}`;
}

function pick(v) {
  return v;
}

function main() {
  const iy = { t: "y", s: "q" };
  const h = held({ inner: iy });
  console.log("held", h.inner.t === "y" ? h.inner.s : h.inner.n);
  const ix = { t: "x", n: 4 };
  const items = [ix, iy];
  const ra = { kind: "one", inner: iy };
  const rb = { kind: "two", items: items };
  for (const o of [seam(ra), seam(rb)]) {
    console.log(o.kind === "one" ? show(o.inner) : o.items.map(show).join(","));
  }
  console.log(pick("plain"));
}

main();
