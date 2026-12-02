// check: no leaks
// Functions that disagree (one gives a value, one nothing) joined with no type from context:
// typed as before wherever that checks, and marked to drop the value only where it doesn't.
const log           = [];

function growS(s        ) {
  return s + "?";
}

function noteS(s        ) {
  log.push("noteS " + s);
}

async function growA(s        ) {
  return s + "!";
}

async function noteA(s        ) {
  log.push("noteA " + s);
}

// Three returns, a named function between two others, both orders.
function sel3(c0         , c1         ) {
  if (c0) {
    return growA;
  }
  if (c1) {
    return noteA;
  }
  return async (s        ) => s + "v";
}

function sel3r(c0         , c1         ) {
  if (c0) {
    return async (s        ) => s + "v";
  }
  if (c1) {
    return noteA;
  }
  return growA;
}

function sel4(c0         , c1         ) {
  if (c0) {
    return (s        ) => s + "a";
  }
  if (c1) {
    return noteS;
  }
  return (s        ) => s + "b";
}

const sel4r = (c0         , c1         ) => {
  if (c0) {
    return noteS;
  }
  if (c1) {
    return (s        ) => s + "a";
  }
  return (s        ) => s + "b";
};

// An arrow with a written result type beside a named function, both orders.
function typed1(c         ) {
  if (c) {
    return growS;
  }
  return (s        )       => {
    log.push("ta " + s);
  };
}

function typed1r(c         ) {
  if (c) {
    return (s        )       => {
      log.push("ta " + s);
    };
  }
  return growS;
}

function typed2(c         ) {
  if (c) {
    return noteS;
  }
  return (s        )         => s + "t";
}

function typed2r(c         ) {
  if (c) {
    return (s        )         => s + "t";
  }
  return noteS;
}

const typed3 = (c         ) => {
  if (c) {
    return growA;
  }
  return async (s        )                => {
    log.push("tA " + s);
  };
};

const typed3r = (c         ) => {
  if (c) {
    return async (s        )                => {
      log.push("tA " + s);
    };
  }
  return growA;
};

function typed4(c         ) {
  if (c) {
    return noteA;
  }
  return async (s        )                  => s + "T";
}

function typed4r(c         ) {
  if (c) {
    return async (s        )                  => s + "T";
  }
  return noteA;
}

// An arrow giving `push`'s new length beside a value arrow of another type, both orders.
function pickPush(c         ) {
  if (c) {
    return (s        ) => log.push(s);
  }
  return (s        ) => s + "r";
}

function pickPushR(c         ) {
  if (c) {
    return (s        ) => s + "r";
  }
  return (s        ) => log.push(s);
}

class K {
  grow(s        ) {
    return s + "k";
  }
}

// `push` arrows side by side with other functions: at one position of nested arrays, through
// returned arrays and in `new Map` entries, joined as before `push` gave its length.
const atTop = [[(s        ) => log.push(s)], [noteS]];

function mkPush(c         ) {
  if (c) {
    return [(s        ) => log.push(s)];
  }
  return [noteS];
}

function mkPushR(c         ) {
  if (c) {
    return [noteS];
  }
  return [(s        ) => log.push(s)];
}

function sideBySide() {
  const t1 = [[(s        ) => log.push(s)], [noteS]];
  t1[0][0]("s1");
  t1[1][0]("s1");
  const t1r = [[noteS], [(s        ) => log.push(s)]];
  t1r[0][0]("s1r");
  t1r[1][0]("s1r");
  const t2 = [[(s        ) => log.push(s)], [growS]];
  t2[0][0]("s2");
  t2[1][0]("s2");
  const t3 = [[(s        ) => log.push(s)], [(s        ) => {
    log.push("n " + s);
  }]];
  t3[1][0]("s3");
  const t4 = [[[(s        ) => log.push(s)]], [[noteS]]];
  t4[0][0][0]("s4");
  t4[1][0][0]("s4");
  const t5 = [[(s        ) => log.push(s)], [noteS], [growS]];
  t5[0][0]("s5");
  t5[2][0]("s5");
  mkPush(true)[0]("m1");
  mkPush(false)[0]("m1");
  mkPushR(true)[0]("m2");
  mkPushR(false)[0]("m2");
  const m = new Map([
    ["a", (s        ) => log.push(s)],
    ["b", growS],
  ]);
  for (const [k, f] of m) {
    f(k);
  }
  atTop[0][0]("top");
  atTop[1][0]("top");
  console.log(log.join(","));
}

async function main() {
  const ok = process.argv.length < 99;
  const k = new K();
  const r3 = await sel3(!ok, !ok)("c");
  const r3r = await sel3r(!ok, !ok)("c");
  await sel3r(!ok, ok)("n");
  const r4 = sel4(!ok, !ok)("d");
  sel4r(!ok, ok)("d");
  sel4r(ok, ok)("n");
  console.log(r3, r3r, r4);
  const t1 = typed1(ok)("a");
  typed1(!ok)("a");
  const t1r = typed1r(!ok)("a");
  typed1r(ok)("a");
  const t2 = typed2(!ok)("b");
  typed2(ok)("b");
  const t2r = typed2r(ok)("b");
  typed2r(!ok)("b");
  const t3 = await typed3(ok)("c");
  await typed3(!ok)("c");
  const t3r = await typed3r(!ok)("c");
  await typed3r(ok)("c");
  const t4 = await typed4(!ok)("d");
  await typed4(ok)("d");
  const t4r = await typed4r(ok)("d");
  await typed4r(!ok)("d");
  console.log(t1, t1r, t2, t2r, t3, t3r, t4, t4r);
  // `?:` of arrows only, one with a written result type, both orders.
  const f1 = ok ? async (s        ) => s + "v" : async (s        )                => {
    log.push("t " + s);
  };
  const r1 = await f1("a");
  const f1r = !ok ? async (s        )                => {
    log.push("t " + s);
  } : async (s        ) => s + "v";
  await f1r("b");
  const f2 = ok ? (s        ) => Promise.resolve(s + "p") : async (s        )                => {};
  const r2 = await f2("c");
  console.log(r1, r2);
  // `push` beside a value arrow: what the `push` gives is dropped.
  const f = !ok ? (s        ) => log.push(s) : (s        ) => s + "b";
  f("a");
  const fr = ok ? (s        ) => s + "b" : (s        ) => log.push(s);
  fr("a");
  const fs = [(s        ) => log.push(s), (s        ) => s + "d"];
  fs[1]("b");
  fs[0]("b");
  const fsr = [(s        ) => s + "d", (s        ) => log.push(s)];
  fsr[1]("b2");
  const g = !ok ? (s        ) => log.push(s) : (s        ) => ({ s });
  g("c");
  pickPush(ok)("d");
  pickPushR(!ok)("d2");
  const h = !ok ? (s        ) => log.push(s) : ok ? (s        ) => s + "c" : (s        ) => {
    for (;;) {}
  };
  h("e");
  const o = ok ? { run: (s        ) => log.push(s) } : { run: k.grow };
  o.run("o");
  sideBySide();
  console.log(log.length, log.join(","));
}

main();
