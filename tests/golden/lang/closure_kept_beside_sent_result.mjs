// The buffered channel holds its four values without calling them.
function box(x) { return { v: x }; }
function replace(o) { o.v = () => {}; }
function kept() {
  let n = 0;
  const bump = () => { n++; };
  const calm = () => {};
  const beside = { cb: calm };
  beside.cb();
  const c = [];
  const local = box(bump);
  c.push(box(calm));
  local.v();

  const first = box(bump);
  const alias = first;
  replace(first);
  c.push(alias);

  let f = bump;
  const index = [0];
  const zero = index[(f = calm, 0)];
  c.push(box(f));

  let g = bump;
  const chosen = zero === 0 ? (g = calm) : (g = calm);
  c.push(box(g));
  n++;
  console.log(n);
}
async function twice(o) {
  return (await o.v()) * 100 + (await o.v());
}
async function moved() {
  let n = 0;
  console.log(await twice(box(async () => { n++; return n; })));
}
kept();
await moved();
