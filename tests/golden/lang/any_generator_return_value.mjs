// Node twin of tests/golden/lang/any_generator_return_value.velt.
function* guarded() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("finally ran");
  }
}

async function* ticks() {
  try {
    yield "a";
    yield "b";
  } finally {
    console.log("async finally ran");
  }
}

async function main() {
  const g = guarded();
  g.next();
  const r = g.return(42);
  console.log(r.value, r.done);
  const after = g.next();
  console.log(after.value, after.done);
  const h = guarded();
  h.next();
  console.log(h.return("seven"));
  const fresh = guarded();
  console.log(fresh.return([1, 2]));
  const done = guarded();
  done.next();
  done.next();
  done.next();
  console.log(done.return(5));
  const plain = guarded();
  plain.next();
  console.log(plain.return());
  const a = ticks();
  await a.next();
  const ar = await a.return(9);
  console.log(ar.value, ar.done);
  const an = await a.next();
  console.log(an.value, an.done);
}

main();
