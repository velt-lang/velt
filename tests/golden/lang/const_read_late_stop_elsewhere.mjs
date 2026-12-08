// The Node twin of tests/golden/lang/const_read_late_stop_elsewhere.velt (the same program without its
// types).
// A `new Promise` executor reaching a `const` read before its declaration has that const's reads
// stop the program (#4408), and only that const's: a forward closure reading another const,
// called in a `try` in another function, throws its `ReferenceError` to that `catch`, as in
// Node (#4505).
function call(f) {
  return f();
}

function unrelated() {
  const a = () => j + 1;
  let s = "";
  try {
    s += call(a);
  } catch (e) {
    s += "caught " + (e).name;
  }
  const j = 1;
  return s + " " + call(a);
}

async function executor() {
  const f = () => k + 1;
  const k = 1;
  const q = new Promise((res) => res(f()));
  return "q " + (await q);
}

// Not called: its executor reads `m` early, which stops the program (#4408).
async function executorEarly() {
  const f = () => m + 1;
  try {
    const p = new Promise((res) => res(f()));
    console.log("p " + (await p));
  } catch (e) {
    console.log("caught " + (e).name);
  }
  const m = 1;
}

async function main() {
  console.log(unrelated());
  console.log(await executor());
  if (unrelated() === "") {
    await executorEarly();
  }
}
main();
