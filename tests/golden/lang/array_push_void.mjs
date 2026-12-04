// check: no leaks
// `push` gives its new length only as a bare call in place. As a branch of a `?:`, awaited, or
// anywhere in a function's inferred result (`[log.push(s)][0]` and `log.push(s) ?? 0` too), it
// gives nothing, as before: functions giving such values join as ones giving nothing. Output =
// Node. A `push` that is a `?:` branch beside `null`, awaited, or an operand of `??` in an
// inferred result gives nothing: written inline in a join, at module level and in a function.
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

// A statement: a call giving nothing `??` a `push`, which main runs too. (The right side runs in
// Node only, #4450; nothing below reads `qlog`.)
function noteV(s        )       {
  qlog.push(s);
}

// Where its type is joined with a call giving nothing (elements of an array literal, nested or
// spread, `?:` branches of objects and arrays, values of an object literal), and where `void`
// is expected, an optional `push` too, `push` gives nothing, as on main. A function written with
// a number result inside an inferred one still gives the length.
const xsJ           = [];
const ysJ           = [];
const mbJ                       = xsJ.length === 0 ? [] : undefined;
function noteJ(s        )       {
  ysJ.push("n" + s);
}
function voidPush()       {
  return mbJ?.push(1);
}
function voidBare()       {
  return xsJ.push(0);
}
function joins() {
  const ok = xsJ.length === 0;
  const a = [xsJ.push(1), noteJ("a")];
  const b = [xsJ.push(2), undefined, noteJ("b")];
  const c = [[xsJ.push(3)], [noteJ("c")]];
  const d = ok ? { n: xsJ.push(4) } : { n: noteJ("d") };
  const e = ok ? [xsJ.push(5)] : [noteJ("e")];
  const f = { g: [xsJ.push(6), noteJ("f")] };
  const h = [...[xsJ.push(7)], noteJ("h")];
  const k = [noteJ("k"), mbJ?.push(8)];
  console.log(a.length, b.length, c.length, d !== null, e.length, f.g.length, h.length, k.length);
  console.log([xsJ.push(9), noteJ("l")].length, xsJ.length, ysJ.length);
  voidPush();
  voidBare();
  const m = () => [1, 2].map((v)         => xsJ.push(v));
  console.log(m().join(","), xsJ.length, mbJ?.length);
}
const aJ = [xsJ.push(10), noteJ("ma")];
const dJ = xsJ.length > 0 ? { n: xsJ.push(11) } : { n: noteJ("md") };

async function main() {
  console.log(aJ.length, dJ !== null, xsJ.length, ysJ.length);
  joins();
  await nullJoins(qok);
  indexJoins(qok);
  noteV("v") ?? qlog.push("w");
}

main();
