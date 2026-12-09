// Node twin of tests/golden/lang/any_generator_return_delegate.velt.
function* inner(stop) {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("inner fin", stop);
    if (stop) {
      return;
    }
  }
}

function* outer(stop) {
  try {
    yield* inner(stop);
    console.log("not reached");
  } finally {
    console.log("outer fin");
  }
}

function* twice() {
  yield* outer(true);
}

function* caught() {
  try {
    yield* inner(true);
  } catch (e) {
    console.log("caught", e);
  }
  console.log("not reached");
}

function* fromValue(stop) {
  const g = inner(stop);
  yield* g;
}

function* echo() {
  try {
    const s = yield 1;
    console.log("got", s);
    yield 2;
  } finally {
    console.log("echo fin");
    return;
  }
}

function* relay() {
  yield* echo();
}

function* ranOut() {
  try {
    yield 1;
  } finally {
    console.log("ran out");
    return;
  }
}

function* goesOn() {
  yield* ranOut();
  yield 9;
}

async function* ainner(stop) {
  try {
    yield 1;
  } finally {
    console.log("ainner fin", stop);
    if (stop) {
      return;
    }
  }
}

async function* aouter(stop) {
  try {
    yield* ainner(stop);
  } finally {
    console.log("aouter fin");
  }
}

async function* afromValue() {
  const g = ainner(true);
  yield* g;
}

async function main() {
  const a = outer(true);
  a.next();
  console.log(a.return(5));
  console.log(a.next());
  const b = outer(false);
  b.next();
  console.log(b.return(6));
  const t = twice();
  t.next();
  console.log(t.return(7));
  const c = caught();
  c.next();
  console.log(c.return(8));
  const v = fromValue(true);
  v.next();
  console.log(v.return(9));
  const w = fromValue(false);
  w.next();
  console.log(w.return(10));
  const r = relay();
  r.next();
  r.next("x");
  const ra = r;
  console.log(ra.return(11));
  const typed = outer(true);
  typed.next();
  console.log(typed.return());
  for (const x of goesOn()) {
    console.log("each", x);
  }
  const aa = aouter(true);
  await aa.next();
  console.log(await aa.return(12));
  const ab = aouter(false);
  await ab.next();
  console.log(await ab.return(13));
  const av = afromValue();
  await av.next();
  console.log(await av.return(14));
}

main();
