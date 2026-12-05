// Node twin of tests/golden/lang/generator_default_throws_typed_value.velt.
class Bad extends Error {}
class Late extends Error {}

function thrower() {
  throw new Bad("default threw");
}

function* gd(n, step = thrower()) {
  yield n + step;
}

function* late(n, step = 1) {
  yield n + step;
  throw new Late("body threw");
}

async function* agd(n, step = thrower()) {
  yield n + step;
}

function run(f, label) {
  let g = null;
  try {
    g = f(1);
    console.log(label + " made");
  } catch (e) {
    console.log(label + " call caught " + e.message);
  }
  try {
    if (g != null) console.log(label + " " + [...g].join(","));
  } catch (e) {
    console.log(label + " next caught " + e.message);
  }
}

const once = run;

async function main() {
  // The default's error is the call's: the `try` around the call catches it.
  const t = gd;
  try {
    console.log([...t(1)]);
  } catch (e) {
    console.log("typed caught " + e.message);
  }
  console.log([...t(1, 2)]);
  // Without the error type written; the call in one `try`, the iteration in another.
  run(gd, "gd");
  // A body's error stays the generator's: it comes from `next()`, not the call.
  run(late, "late");
  const fs = [gd, late];
  for (const f of fs) {
    try {
      const g = f(5);
      console.log("array made");
      for (const v of g) console.log("array " + v);
    } catch (e) {
      console.log("array caught " + e.message);
    }
  }
  // An arrow whose call throws before it returns a generator: the call's error too.
  const arrow = (n) => gd(n, n + thrower());
  try {
    console.log([...arrow(1)]);
  } catch (e) {
    console.log("arrow caught " + e.message);
  }
  // The same through a callback parameter: the call's `try` catches it, not the iteration's.
  run((n, step) => gd(n, (step ?? 0) + thrower()), "arrow2");
  // An async generator's default throws at the call too.
  const a = agd;
  try {
    const it = a(1);
    console.log("async made");
    console.log((await it.next()).value);
  } catch (e) {
    console.log("async caught " + e.message);
  }
  once((n) => gd(n, thrower()), "once arrow");
  once(function* (n) {
    yield n;
    throw new Late("expression body threw");
  }, "once expression");
}

main();
