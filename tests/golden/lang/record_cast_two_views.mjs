// The Node twin of tests/golden/lang/record_cast_two_views.velt (the same program without its
// types).

function numbers(g) {
  const rs = g;
  const r = g;
  console.log(rs["s"], r["a"]);
  rs["a"] = 5;
  console.log(g.a, r["a"], rs["a"]);
  const r2 = g;
  console.log(r2 === r, Object.keys(rs).join(","));
}

function anyValues(g) {
  const ra = g;
  const r = g;
  ra["a"] = 7;
  console.log(g.a, r["a"], typeof r["a"], ra["s"]);
}

function recordSource() {
  const h = { a: 1, s: "x" };
  const hn = h;
  const ha = h;
  ha["a"] = "x1";
  console.log(h["a"], typeof hn["a"], ha["s"]);
}

function wholeReads() {
  const g = { a: 1, b: 2 };
  const rs = g;
  const r = g;
  console.log(Object.values(r).join(","), JSON.stringify(rs));
  console.log(Object.values(rs).join(","), JSON.stringify(r));
  const ra = g;
  console.log(Object.entries(ra).join(";"), Object.values(r).join(","));
}

function main() {
  const g = { a: 1, s: "str" };
  numbers(g);
  anyValues(g);
  console.log(g.a, g.s);
  recordSource();
  wholeReads();
}

main();
