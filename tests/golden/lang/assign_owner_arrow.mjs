// `q.v = f(i)` with `f` an arrow a module's `const` or `let` holds: the object `q` names before the
// call gets the value, whether the arrow, one it calls, or one put in its place later assigns `q`
// (#5584).
// Node twin: assign_owner_arrow.mjs.
// check: no leaks
                                     
let q = { v: 1, w: 2 };
const plain = (i) => (i * 3) % 11;
const swap = (i) => {
  q = { v: 100, w: i };
  return i;
};
const through = (i) => swap(i) + 1;
const some = (i) => (i % 2 === 0 ? swap(i) : plain(i));
let kept = (i) => i + 1;
let changed = (i) => i + 2;

function step(f, i) {
  const old = q;
  switch (f) {
    case "plain":
      q.v = plain(i);
      break;
    case "swap":
      q.v = swap(i);
      break;
    case "through":
      q.v = through(i);
      break;
    case "some":
      q.v = some(i);
      break;
    case "kept":
      q.v = kept(i);
      break;
    case "changed":
      q.v = changed(i);
      break;
    case "number":
      q.v = parseInt("4" + i);
      break;
  }
  return `${f} ${old.v},${old.w} ${q.v},${q.w} ${old === q}`;
}

for (const f of ["plain", "swap", "through", "some", "kept", "changed", "number"]) {
  console.log(step(f, 4));
  console.log(step(f, 5));
}
changed = (i) => swap(i) * 2;
console.log(step("changed", 6));

// Without a second name for the old object.
let alone = { v: 1, w: 2 };
const reset = (i) => {
  alone = { v: 50, w: i };
  return i;
};
function run() {
  let t = 0;
  for (let i = 0; i < 5; i++) {
    alone.v = reset(i);
    t += alone.v * 10 + alone.w;
    alone.v = plain(i);
    t += alone.v;
  }
  return t;
}
console.log(run());
