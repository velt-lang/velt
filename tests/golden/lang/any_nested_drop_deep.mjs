// The Node twin of tests/golden/lang/any_nested_drop_deep.velt; its .out is what Node 22 prints.
function arrays(n) {
  let v = [];
  for (let i = 0; i < n; i++) {
    v = [v];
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


// Held by module constants, dropped when the program ends (as the issue's program does).
const a = arrays(1000000);
const o = objects(1000000);
const m = mixed(1000000);
console.log("arrays");
console.log("objects");
console.log("mixed");
console.log("done");
