// The Node twin of tests/golden/lang/fn_value_adapter_aliased_params.velt; its .out is what Node 22 prints.
"use strict";





function makeOps(tag) {
  let calls = 0;
  // Captures `calls` and `tag`: a closure.
  function move(from, to, before, note, extra = 0) {
    calls++;
    from.n -= 1;
    to.n += 1 + extra;
    from.log.push(tag + calls + note(from));
    to.log.push("in" + to.n + (before === null ? "" : "^" + before.n));
  }
  // Captures nothing: a nested free function.
  function plain(from, to, before, note, extra = 10) {
    from.n -= extra;
    to.n += extra;
    to.log.push("plain" + note(to) + (before === null ? "" : "^"));
  }
  // Captures nothing, and is a value only through the wrapper.
  function swap(from, to, before, note, times = 1) {
    for (let i = 0; i < times; i++) {
      const n = from.n;
      from.n = to.n;
      to.n = n;
    }
    from.log.push("swap" + note(from) + (before === null ? "" : "^"));
  }
  return { move, moveAll: move, plain, plainAll: plain, swap };
}

const ops = makeOps("m");
const a = { n: 5, log: [] };
const b = { n: 0, log: [] };
const c = { n: 9, log: [] };
const show = (x) => ":" + x.n;
ops.move(a, b, null, show);
ops.move(b, a, c, show);
ops.moveAll(a, b, null, show, 2);
ops.plain(a, b, c, show);
ops.plain(b, a, null, show);
ops.plainAll(c, a, null, show, 1);
ops.swap(a, c, b, show);
console.log(a.n, b.n);
console.log(a.log.join(","));
console.log(b.log.join(","));
console.log(c.n, c.log.join(","));
