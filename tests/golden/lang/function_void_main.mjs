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

// Functions giving `push`'s value without being a `push` arrow where they join: a named function,
// a method, a constant and an arrow calling one. An inferred result never comes from `push`, so
// each gives nothing and joins as before; both orders, in arrays, nested arrays, objects, `?:`
// and `return`.
function pushS(s        ) {
  return log.push(s);
}

const pushP = (s        ) => log.push(s);

class KA {
  add(s        ) {
    return log.push(s);
  }
}

const ka = new KA();

function selP(c         ) {
  if (c) {
    return pushP;
  }
  return (s        ) => s + "r";
}

function selPR(c         ) {
  if (c) {
    return (s        ) => s + "r";
  }
  return pushP;
}

const heldTop = [[pushP], [growS]];
heldTop[0][0]("top0");
heldTop[1][0]("top1");
const heldTopS = [pushS, growS];
heldTopS[0]("top2");

// A `?:` of `push`es (nested too) as a function's inferred result gives nothing as well.
const okTop = process.argv.length < 99;
const tP = (s        ) => (okTop ? log.push(s) : log.push("x"));
function tN(s        ) {
  return okTop ? log.push(s) : log.push("x");
}
const tPN = (s        ) => (okTop ? (!okTop ? log.push(s) : log.push("y")) : log.push("x"));
const condTop = [tP, growS];
condTop[0]("ct0");
condTop[1]("ct1");

function cond() {
  const a = [tP, growS];
  a[0]("a");
  a[1]("a");
  const b = [[tN], [growS]];
  b[0][0]("b0");
  b[1][0]("b");
  const c = [{ f: (s        ) => (okTop ? log.push(s) : log.push("x")) }, { f: (s        ) => s + "c" }];
  c[0].f("c0");
  c[1].f("c");
  const d = [tPN, growS];
  d[0]("d");
  const e = !okTop ? tN : (s        ) => s + "e";
  e("e");
  console.log(log.join(","));
}

// Only the `push` branches give nothing: the others keep their types (`void | undefined`).
const fU = (s        ) => (okTop ? log.push(s) : undefined);
function gU(s        ) {
  return okTop ? log.push(s) : undefined;
}
const hN = (s        ) => (okTop ? log.push(s) : null);
const rU = (s        ) => (!okTop ? undefined : log.push(s));
const bU = (s        ) => {
  return okTop ? log.push(s) : undefined;
};
const aU = async (s        ) => (okTop ? log.push(s) : undefined);
class Items {
  items           = [];
  put(s        ) {
    return okTop ? this.items.push(s) : undefined;
  }
}
fU("u1");
gU("u2");
const top3 = hN("u3") === null;

// A block-body `push` arrow returned beside a value function, its call's result kept.
function pickB(c         ) {
  if (c) {
    return (s        ) => {
      return log.push(s);
    };
  }
  return growS;
}

async function undefBranches() {
  console.log(top3, hN("u4") === null);
  rU("u5");
  bU("u6");
  await aU("u7");
  const it = new Items();
  it.put("i");
  ["m1", "m2"].map((s) => (okTop ? log.push(s) : undefined));
  const objs = [{ f: gU }, { f: noteS }];
  objs[0].f("o1");
  const kept = pickB(true)("b1");
  pickB(false)("b2");
  console.log(it.items.join(","), log.join(","));
}

function held(ok         ) {
  const a = [pushP, growS];
  a[0]("a");
  a[1]("a");
  const ar = [growS, pushP];
  ar[1]("ar");
  const b = [[pushS], [growS]];
  b[0][0]("b");
  b[1][0]("b");
  const c = [{ f: ka.add }, { f: (s        ) => s + "c" }];
  c[0].f("c");
  c[1].f("c");
  const cr = [{ f: (s        ) => s + "c" }, { f: ka.add }];
  cr[1].f("cr");
  const d = [(s        ) => pushP(s), (s        )         => s + "d"];
  d[0]("d");
  d[1]("d");
  const dr = [(s        )         => s + "d", (s        ) => pushP(s)];
  dr[1]("dr");
  const e = !ok ? pushP : (s        ) => s + "e";
  e("e");
  const er = ok ? (s        ) => s + "e" : pushP;
  er("er");
  const e2 = ok ? pushP : (s        ) => s + "e";
  e2("e2");
  selP(ok)("f");
  selP(!ok)("f2");
  selPR(ok)("fr");
  selPR(!ok)("fr2");
  console.log(log.join(","));
}

// Where its value is used in place, `push` gives the new length: an initializer, an operand, an
// argument, a condition, `&&`, a written result type, a function type from context.
function counted(s        )         {
  return log.push(s);
}

function inPlace(ok         ) {
  log.length = 0;
  const n = log.push("i1");
  const t = log.push("i2") + 0.5;
  const str = String(log.push("i3"));
  let cond = "no";
  if (log.push("i4") > 3) {
    cond = "yes";
  }
  const neg = -log.push("i5");
  const typed                        = (s) => log.push(s);
  console.log(n, t, str, cond, neg, counted("i6"), typed("i7") * 2, log.join(","));
  log.length = 0;
}

// A `push` that is a `?:` branch beside `null`, an operand of `??` or awaited gives nothing, as
// before `push` gave its length: written inline in a join, at module level and in a function.
const qlog           = [];
const qok = process.argv.length < 99;
function noteQ(s        ) {
  qlog.push("n" + s);
}
function growQ(s        ) {
  return s + "?";
}
function nlQ(s        ) {
  return qlog.push(s) ?? 0;
}
const qa = [[(s        ) => (!qok ? null : qlog.push(s))], [noteQ]];
qa[0][0]("A");
qa[1][0]("B");
const qf                      = qok ? (s        ) => (!qok ? null : qlog.push(s)) : growQ;
qf("C");
const qg                      = qok ? (s        ) => (qok ? qlog.push(s) : null) : growQ;
qg("D");
const qn = [(s        ) => qlog.push(s) ?? 0, growQ];
qn[0]("E");
const qw = [noteQ, async (s        ) => await qlog.push(s)];
qw[1]("F");
console.log(qlog.join(","));

async function nullJoins(ok         ) {
  qlog.length = 0;
  const a = [[(s        ) => (!ok ? null : qlog.push(s))], [noteQ]];
  a[0][0]("a");
  a[1][0]("b");
  const f                      = ok ? (s        ) => (!ok ? null : qlog.push(s)) : growQ;
  f("c");
  const g                      = ok ? (s        ) => (ok ? qlog.push(s) : null) : growQ;
  g("d");
  const o = [{ f: (s        ) => (ok ? qlog.push(s) : null) }, { f: noteQ }];
  o[0].f("e");
  const n = [(s        ) => qlog.push(s) ?? 0, growQ];
  n[0]("f");
  const u = [(s        ) => qlog.push(s) ?? undefined, growQ];
  u[0]("g");
  const named = [nlQ, growQ];
  named[0]("h");
  const w = [noteQ, async (s        ) => await qlog.push(s)];
  await w[1]("i");
  const wb = [noteQ, async (s        ) => {
    return await qlog.push(s);
  }];
  await wb[1]("j");
  console.log(qlog.join(","));
}

// Every `push` in a function's inferred result gives nothing (`[log.push(s)][0]` too), so such
// an arrow is `void` as before `push` gave its length, beside a `?:` with `null` or `undefined`
// or a `push ?? 0`, in nested arrays, objects, `Map` entries, arrays and `return`s.
function pickQ(c         ) {
  if (c) {
    return (s        ) => (qok ? qlog.push(s) : null);
  }
  return (s        ) => [qlog.push(s)][0];
}
function pickN(c         ) {
  if (c) {
    return (s        ) => qlog.push(s) ?? 0;
  }
  return noteQ;
}
function indexJoins(ok         ) {
  qlog.length = 0;
  const a = [[(s        ) => (ok ? qlog.push(s) : null)], [(s        ) => [qlog.push(s)][0]]];
  a[0][0]("a");
  a[1][0]("a2");
  const o = [{ f: (s        ) => (ok ? qlog.push(s) : undefined) }, { f: (s        ) => [qlog.push(s)][0] }];
  o[0].f("o");
  o[1].f("o2");
  const m = new Map([["m", (s        ) => (!ok ? null : qlog.push(s))], ["m2", (s        ) => [qlog.push(s)][0]]]);
  for (const [k, f] of m) {
    f(k);
  }
  pickQ(ok)("r");
  pickQ(!ok)("r2");
  const n = [[(s        ) => qlog.push(s) ?? 0], [noteQ]];
  n[0][0]("n");
  const no = [{ f: (s        ) => qlog.push(s) ?? 0 }, { f: noteQ }];
  no[0].f("no");
  const ni = [(s        ) => qlog.push(s) ?? 0, (s        ) => [qlog.push(s)][0]];
  ni[0]("ni");
  ni[1]("ni2");
  pickN(ok)("p");
  pickN(!ok)("p2");
  const d = [(s        ) => (ok ? qlog.push(s) : null), (s        ) => qlog.push(s) ?? 0];
  d[0]("d");
  d[1]("d2");
  console.log(qlog.join(","));
}

// Functions joined inside nested arrays, objects and `Map` entries, none giving a `push`
// length: typed as before wherever the whole join checks that way. Results kept too.
const qna = [[(s        ) => (qok ? noteQ(s) : undefined)], [(s        ) => void noteQ(s)]];
qna[0][0]("A");
qna[1][0]("B");
const qno = [{ f: (s        ) => (qok ? noteQ(s) : undefined) }, { f: (s        ) => noteQ(s) ?? 0 }];
qno[0].f("C");
qno[1].f("D");
const qnb = [[(s        ) => void noteQ(s)], [(s        ) => { qlog.push("v" + s); }]];
const qnr = qnb[0][0]("E");
console.log(typeof qnr, qlog.join(","));
function nestedJoins(ok         ) {
  qlog.length = 0;
  const a = [[(s        ) => (ok ? noteQ(s) : undefined)], [(s        ) => void noteQ(s)]];
  a[0][0]("a");
  a[1][0]("b");
  const o = [{ f: (s        ) => (ok ? noteQ(s) : undefined) }, { f: (s        ) => noteQ(s) ?? 0 }];
  o[0].f("c");
  o[1].f("d");
  const b = [[(s        ) => void noteQ(s)], [(s        ) => { qlog.push("v" + s); }]];
  const r = b[0][0]("e");
  const m = new Map([["f", (s        ) => (!ok ? null : noteQ(s))], ["g", (s        ) => noteQ(s) ?? 0]]);
  for (const [k, f] of m) {
    f(k);
  }
  // A `?:` whose first branch is `null`, beside a function giving a value.
  const v = [growQ, (s        ) => (!ok ? null : noteQ(s))];
  v[1]("h");
  console.log(typeof r, qlog.join(","));
}

async function main() {
  const ok = process.argv.length < 99;
  held(ok);
  cond();
  await undefBranches();
  inPlace(ok);
  await nullJoins(ok);
  indexJoins(ok);
  nestedJoins(ok);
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
