// Node twin of fn_bound_void_nested.velt.
// A callback in an object, tuple or rest argument needs the declared bound
// even when another argument supplies the same type parameter directly.
function after(f, o) {
  const cb = o.cb;
  f();
  cb();
}
function before(o, f) {
  const cb = o.cb;
  cb();
  f();
}
function rest(f, ...more) {
  f();
  for (const cb of more) cb();
}
function pair(f, p) {
  f();
  p[0]();
  p[1]();
}
after(() => 1, { cb: () => 2 });
after(() => {}, { cb: () => {} });
after(() => 1, { cb: () => {} });
before({ cb: () => 1 }, () => 2);
rest(() => 1, () => {}, () => "s");
pair(() => 1, [() => {}, () => 2]);

let count = 0;
after(() => ++count, { cb: () => { count++; } });
before({ cb: () => ++count }, () => { count++; });
rest(() => ++count, () => { count++; }, () => ++count);
pair(() => ++count, [() => { count++; }, () => ++count]);
console.log(count);

// A different parameter inside the object must not close T.
function keep(f, o) {
  return f();
}
console.log(keep(() => 42, { x: "other" }));
