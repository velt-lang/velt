// The Node twin of tests/golden/lang/any_nested_drop_deep.velt; its .out is what Node 22 prints.
function arrays(n) {
  let v = [];
  for (let i = 0; i < n; i++) {
    v = [v];
  }
  return v;
}

function wide(n) {
  let v = [];
  for (let i = 0; i < n; i++) {
    v = [v, i, "s"];
  }
  return v;
}

function objects(n) {
  let v = { end: true };
  for (let i = 0; i < n; i++) {
    v = { next: v };
  }
  return v;
}

function mixed(n) {
  let v = [];
  for (let i = 0; i < n; i++) {
    v = i % 2 === 0 ? [v] : { next: v };
  }
  return v;
}

// Made and dropped in this function, a round at a time.
function round(n) {
  const v = arrays(n);
  return Array.isArray(v);
}

const a = arrays(1000000);
const w = wide(1000000);
const o = objects(1000000);
const m = mixed(1000000);
console.log("arrays");
console.log("wide");
console.log("objects");
console.log("mixed");
for (let r = 0; r < 3; r++) {
  console.log("round", r, round(300000));
}
console.log("done");
