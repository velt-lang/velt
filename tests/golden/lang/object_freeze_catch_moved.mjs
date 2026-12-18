// The Node twin of tests/golden/lang/object_freeze_catch_moved.velt; its .out is what Node 22
// prints.
function make(v) {
  const cell = { value: v, count: 1 };
  return Object.freeze(cell);
}

function up(xs) {
  return xs;
}

function closure(c, a) {
  try {
    const k = [a].map((s) => s + "!");
    c.value = k;
    console.log("wrote");
  } catch (e) {
    console.log("closure threw", e instanceof TypeError);
  }
}

function mapped(c, a) {
  try {
    c.value = [a].map((s) => s + "!");
    console.log("wrote");
  } catch (e) {
    console.log("mapped threw", e instanceof TypeError);
  }
}

function called(c, a) {
  try {
    c.value = up([a]);
    console.log("wrote");
  } catch (e) {
    console.log("called threw", e instanceof TypeError);
  }
}

function keyed(c, k) {
  try {
    c[k] = 4;
    console.log("wrote");
  } catch (e) {
    console.log("keyed threw", e instanceof TypeError);
  }
}

function named(c) {
  try {
    c.count = 5;
    console.log("wrote");
  } catch (e) {
    console.log("named threw", e instanceof TypeError);
  }
}

function generic(c, a) {
  try {
    c.value = [a].map((s) => String(s));
    console.log("wrote");
  } catch (e) {
    console.log("generic threw", e instanceof TypeError);
  }
}

function open(c, a, k) {
  try {
    c.value = up([a]);
    c[k] = 7;
    console.log("open wrote", c.value.join(","), c.count);
  } catch (e) {
    console.log("open threw", e instanceof TypeError);
  }
}

const c = make(["x"]);
closure(c, "a");
mapped(c, "b");
called(c, "c");
keyed(c, "count");
named(c);
generic(c, 3);
generic(c, "s");
console.log(c.value.join(","), c.count);
open({ value: ["y"], count: 0 }, "d", "count");
