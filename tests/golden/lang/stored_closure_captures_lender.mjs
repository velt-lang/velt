// The Node twin of tests/golden/lang/stored_closure_captures_lender.velt; its .out is what Node 22 prints.
"use strict";

function addReporter(hooks) {
  hooks.push(() => "hooks " + hooks.length);
}

function keep(into, h) {
  into.push(h);
}

function addCounter(hooks) {
  keep(hooks, () => "count " + hooks.length);
}

// The params of a closure may be one array.
const pair = (list, other) => {
  list.push(() => "other " + other.length);
};

const hs = [];
addReporter(hs);
addCounter(hs);
pair(hs, hs);
const other = [];
pair(hs, other);
other.push(() => "x");
for (const h of hs) console.log(h());
