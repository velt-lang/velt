// The Node twin of tests/golden/lang/null_bang_fn_array.velt; its .out is what Node 22 prints.
"use strict";

class Unused {
  items = null;
  onDone = null;
}

function neverCalled() {
  const f = null;
  const a = null;
  const g = null;
  const u = undefined;
  return f() + a.length + (g("x") ? 1 : 0) + u.length;
}

function run(cb = null) {
  return cb();
}

function scaler(k) {
  if (k > 100) return null;
  return (x) => x * k;
}

function take(cb) {
  cb();
}

function main() {
  const flag = Math.random() > 2;
  const f = flag ? null : () => 1;
  console.log(f());
  console.log(run(() => 5), run(() => 6));
  console.log(scaler(1)(3));
  let cb = () => {};
  if (flag) {
    cb = null;
    take(null);
  }
  const holder = { done: flag ? null : () => {} };
  const list = [flag ? null : () => {}];
  cb();
  holder.done();
  list[0]();
  console.log("ok", list.length, flag ? neverCalled() : 0, flag ? new Unused().items.length : -1);
}

main();
