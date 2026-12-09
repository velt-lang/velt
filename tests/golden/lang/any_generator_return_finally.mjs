// Node twin of tests/golden/lang/any_generator_return_finally.velt.
function* early() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("fin");
    return;
  }
}

function* maybe(stop) {
  try {
    yield 1;
  } finally {
    if (stop) {
      return;
    }
    console.log("kept");
  }
}

function* nested() {
  try {
    try {
      yield 1;
    } finally {
      console.log("inner");
      return;
    }
  } finally {
    console.log("outer");
  }
}

async function* asyncEarly() {
  try {
    yield 1;
  } finally {
    console.log("async fin");
    return;
  }
}

async function* asyncPlain() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("async plain fin");
  }
}

let me = undefined;

function* selfish(withValue) {
  try {
    if (withValue) {
      me.return(1);
    } else {
      me.return();
    }
  } catch (e) {
    const err = e;
    console.log("caught", err instanceof TypeError, err.message);
  }
  yield 7;
}

async function main() {
  const g = early();
  g.next();
  console.log(g.return(42));
  console.log(g.next());
  const kept = maybe(false);
  kept.next();
  console.log(kept.return("v"));
  const stopped = maybe(true);
  stopped.next();
  console.log(stopped.return("v"));
  const n = nested();
  n.next();
  console.log(n.return(3));
  const a = asyncEarly();
  await a.next();
  console.log(await a.return(9));
  const p = asyncPlain();
  await p.next();
  console.log(await p.return(Promise.resolve(5)));
  const q = asyncPlain();
  await q.next();
  try {
    await q.return(Promise.reject(new Error("rej")));
  } catch (e) {
    const err = e;
    console.log("rejected", err.message);
  }
  console.log(await q.next());
  me = selfish(true);
  console.log(me.next());
  me = selfish(false);
  console.log(me.next());
}

main();
