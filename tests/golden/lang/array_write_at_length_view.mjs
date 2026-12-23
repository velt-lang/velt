// Node twin of array_write_at_length_view.velt.
class H {
  xs = ["a"];
  ns = [];
  mixed = [];
  rows = [];
}
function wrap(t) {
  return new Proxy(t, {});
}
function put(to, v) {
  to[to.length] = v;
}
function copy(from) {
  const out = [];
  for (let i = 0; i < from.length; i++) out[i] = from[i] + "!";
  return out;
}
function next(log, v) {
  log[log.length] = "next " + v;
  return v;
}
function main() {
  const h = new H();
  h.xs[h.xs.length] = "b";
  put(h.xs, "c");
  h.xs[0] = "A";
  console.log(h.xs.join(), h.xs.length);
  const s = ["a"];
  s[1] = "b";
  let n = 2;
  s[n++] = "c";
  console.log(s.join(), n, copy(s).join());
  for (let i = 0; i < 5; i++) h.ns[i] = i * 1.5;
  h.mixed[0] = 1;
  h.mixed[1] = "one";
  h.rows[0] = [];
  h.rows[h.rows.length - 1][0] = "r0";
  h.rows[1] = ["r1"];
  h.rows[1][1] = "r2";
  console.log(h.ns.join(), h.mixed.join(), JSON.stringify(h.rows));
  const log = [];
  const got = h.xs[h.xs.length] = next(log, "d");
  console.log(got, h.xs.join(), log.join());
  const p = wrap(h);
  p.xs[p.xs.length] = "e";
  put(p.xs, "f");
  p.ns[p.ns.length] = 9;
  console.log(h.xs.join(), p.xs.length, h.ns.join());
  const raw = ["x", "y", "z"];
  const view = raw;
  view[3] = "w";
  put(view, "v");
  view[1] = "Y";
  console.log(raw.join(), raw.length, view.join(), view.length);
  const empty = [];
  const typed = empty;
  for (let i = 0; i < 4; i++) typed[i] = "t" + i;
  console.log(empty.join(), typed.length);
  raw.push("late");
  view[view.length] = "last";
  console.log(raw.join(), view[5], view[6]);
  console.log(s.length, h.rows.length);
}
main();
