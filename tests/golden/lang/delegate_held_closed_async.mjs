// check: no leaks
// As delegate_held_closed.velt, where the loops are in async functions and async generators, and
// for an async generator held as one of a wider error type (#5938).
function* sync(n) {
  try {
    yield 1;
    yield 2;
    yield 3;
  } finally {
    console.log("closed", n);
  }
}

const h1 = sync("h1");
const h2 = sync("h2");
const h3 = sync("h3");
const h4 = sync("h4");

function* o(g) {
  yield* g;
}

async function f(g) {
  for (const v of o(g)) {
    await null;
    return v;
  }
  return 0;
}

async function* ag(g) {
  for (const v of o(g)) {
    yield v;
  }
}

async function loops() {
  console.log(await f(h1), "end 1");
  console.log(h1.next().done);
  for await (const v of ag(h2)) {
    console.log(v);
    break;
  }
  console.log("end 2", h2.next().done);
  const g = ag(h3);
  console.log((await g.next()).value);
  await g.return();
  console.log("end 3", h3.next().done);
  async function* yy() {
    yield* h4;
  }
  for await (const v of yy()) {
    console.log(v);
    break;
  }
  console.log("end 4", h4.next().done);
}

async function* asyncInner(n) {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("closed", n);
  }
}

async function* bad(n) {
  if (n < 0) {
    throw new RangeError("neg");
  }
  yield n;
}

async function widened() {
  const h3 = asyncInner("typed");
  const pick = (b) => b ? h3 : bad(1);
  for await (const v of pick(true)) {
    console.log(v);
    break;
  }
  console.log("end 3");
  const h4 = asyncInner("unstarted");
  const g = h4;
  await g.return();
  console.log((await h4.next()).done);
  const h5 = asyncInner("dropped");
  {
    const g5 = h5;
    console.log((await g5.next()).value);
  }
  console.log((await h5.next()).value);
  await h5.return();
}

async function main() {
  await loops();
  await widened();
}

main();
