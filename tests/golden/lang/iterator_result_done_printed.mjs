// The Node twin of tests/golden/lang/iterator_result_done_printed.velt (the same program without
// its types).
function* g() {
  yield 1;
}
async function* ag() {
  yield 1;
}
function finished() {
  return { value: undefined, done: true };
}
class Cnt {
  i = 0;
  next() {
    this.i++;
    if (this.i > 1) {
      return { done: true };
    }
    return { value: this.i, done: false };
  }
}
async function main() {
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
  const c = new Cnt();
  console.log(c.next(), c.next());
  const own = c.next();
  console.log("value" in own, JSON.stringify(own), own.value);
  const h = new Set([1, 2]).values().map((x) => x * 2);
  h.next();
  h.next();
  const hr = h.next();
  console.log(hr, "value" in hr);
  const s = new Set([1]).values();
  s.next();
  const sr = s.next();
  console.log(sr, "value" in sr);
  const ai = ag();
  console.log(await ai.next(), await ai.return(), await ai.next());
}
main();
