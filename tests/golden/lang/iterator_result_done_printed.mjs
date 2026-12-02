// The Node twin of tests/golden/lang/iterator_result_done_printed.velt (the same program without
// its types).
function* g() {
  yield 1;
}
function finished() {
  return { value: undefined, done: true };
}
function main() {
  const it = g();
  console.log(it.next());
  const r = it.next();
  console.log(r);
  console.log("value" in r, JSON.stringify(r), r.value === undefined);
  const a = [1][Symbol.iterator]();
  a.next();
  console.log(a.next());
  const m = new Map([[1, 2]]).keys();
  m.next();
  console.log(m.next());
  console.log("x"[Symbol.iterator]().next(), ""[Symbol.iterator]().next());
  const f = finished();
  console.log(f, f.value);
}
main();
