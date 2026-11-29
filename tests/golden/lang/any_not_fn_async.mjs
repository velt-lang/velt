// Node twin of any_not_fn_async.velt: the same program with its types removed.
const o = { ob: 5, f: (x) => x + 1 };

async function decl() {
  o.ob();
}

function run(f) {
  return f();
}

async function runA(f) {
  return await f();
}

function runV(f) {
  return f();
}

async function finallyAfterThrow() {
  try {
    throw new Error("first");
  } finally {
    o.ob();
  }
}

async function finallyAfterReturn() {
  try {
    return 1;
  } finally {
    o.ob();
  }
}

async function* agen() {
  yield 1;
  o.ob();
}

async function inArgs() {
  await Promise.resolve(o.ob());
}

async function nested() {
  await (async () => {
    await (async () => {
      o.ob();
    })();
  })();
}

async function optional() {
  o?.ob();
}

async function inFinally() {
  try {
    console.log("try body");
  } finally {
    o.ob();
  }
}

async function inCatch() {
  try {
    throw new Error("first");
  } catch (e) {
    o.ob();
  }
}

async function afterAwait() {
  const v = await Promise.resolve(2);
  console.log("awaited", v);
  return o.ob(v);
}

class Odd extends Error {
  n = 3;
}

async function finallyPastCatch(x) {
  try {
    if (x > 1) throw new Odd("odd");
    return 1;
  } catch (e) {
    console.log("odd", e.n);
    return 2;
  } finally {
    o.ob();
  }
}

function finallyInTry() {
  try {
    try {
      console.log("inner body");
    } finally {
      o.ob();
    }
  } catch (e) {
    console.log("outer catch", e.message);
  }
}

async function report(what, p) {
  try {
    await p;
    console.log(what, "resolved");
  } catch (e) {
    console.log(what, e.name, e.message.endsWith("is not a function"));
  }
}

async function main() {
  const p = (async () => {
    o.ob();
  })();
  try {
    await p;
  } catch (e) {
    console.log("arrow", e.message);
  }
  await report("decl", decl());
  await report("run", run(async () => o.ob()));
  await report("runA", runA(async () => o.ob()));
  await report("runV", runV(async () => {
    o.ob();
  }));
  await report("finally after throw", finallyAfterThrow());
  await report("finally after return", finallyAfterReturn());
  await report("finally past catch", finallyPastCatch(1));
  await report("finally past catch", finallyPastCatch(2));
  const g = agen();
  console.log((await g.next()).value);
  await report("async gen", g.next());
  await report("await operand", inArgs());
  await report("nested", nested());
  await report("optional", optional());
  await report("finally", inFinally());
  await report("catch body", inCatch());
  await report("after await", afterAwait());
  await report("then", Promise.resolve(1).then((v) => o.ob(v)));
  finallyInTry();
  console.log(o.f(1), await (async () => o.f(2))());
}

main();
