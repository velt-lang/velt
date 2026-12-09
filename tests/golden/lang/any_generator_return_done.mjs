// Node twin of tests/golden/lang/any_generator_return_done.velt.
function* two() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("two fin");
  }
}

function* chain() {
  yield* two();
  yield* two();
  yield 3;
}

function* catcher() {
  try {
    yield 1;
  } catch (e) {
    console.log("caught", e.message);
  }
  yield 2;
}

function main() {
  const c = catcher();
  c.next();
  console.log(c.throw(new Error("in")));
  const g = two();
  g.next();
  g.next();
  g.next();
  console.log(g.return(5));
  console.log(g.return(6));
  const ch = chain();
  for (let i = 0; i < 6; i++) {
    console.log(ch.next());
  }
  const early = chain();
  early.next();
  early.next();
  early.next();
  console.log(early.return(7));
}

main();
