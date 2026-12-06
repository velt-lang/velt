// The Node twin of tests/golden/lang/comma_operator.velt (the same program without its types).
const seen           = [];

function t   (k        , v   )    {
  seen.push(k);
  return v;
}

function note(s        )       {
  seen.push(s);
}

function ret(n        )         {
  return note("ret"), n * 2;
}

function retVoid()       {
  return note("a"), note("b");
}

function thrown(n        )         {
  if (n > 1) {
    throw (note("throw"), new Error("thrown"));
  }
  return n;
}

class Counter {
  n         = (note("field"), 7);
  next()         {
    return this.n++, this.n;
  }
}

// Types stated by the last operand: fields and parameters with no annotation.
class Inferred {
  n = (note("ifield"), 7);
  s = (note("sfield"), "str");
  m = (note("mfield"), [1, 2]);
}

function defaults(y = (note("idefault"), 3), z = (0, "z")) {
  return y + z.length;
}

let current               = null;

function load(i        )               {
  return i < 2 ? { x: i, y: i * 2 } : null;
}

function* gen()                    {
  yield (note("y1"), 1);
  yield 2, yield 3;
}

async function later(n        )                  {
  await null;
  note(`later${n}`);
  return n;
}

// `await` and `yield` in a list of updates.
async function updates()                  {
  let r = "";
  for (let i = 0; i < 3; await null, r += await later(10), i++) {
    if (i === 1) {
      continue;
    }
    r += "i" + i;
  }
  return r;
}

function* yields()                    {
  for (let i = 0; i < 3; yield i, i++) {}
}

async function waits()                  {
  const a = (await later(1), await later(2));
  return await later(3), a + 1;
}

function main()       {
  let i = 0;
  const j = (i++, i + 1);
  console.log(j, i);
  let a = 1;
  let b = 2;
  (a = b, b = 10);
  a++, b++;
  console.log(a, b, (a, b), ((a, b), a), (a++, b++, a + b));

  // Order, nested.
  console.log((t("1", 0), t("2", 0), (t("3", 0), t("4", 5))), seen.join(" "));
  console.log(ret(4), (retVoid(), seen.length));

  // Not in arguments, elements and initializers, where a comma separates.
  const f = (x        , y         = (note("default"), 3))         => x + y;
  console.log(f((1, 2)), f((1, 2), (3, 4)), [(1, 2), 3], { p: (1, 2), q: 3 });
  const g = (x        )         => (note("arrow"), x + 1);
  const h = (x        ) => (x++, x);
  console.log(g(1), h(1), `${(1, 2)} ${a, b}`);

  // Heads.
  if ((a = 5, a > 4)) {
    console.log("if", a);
  }
  if (a = 6, a > 4) {
    console.log("if", a);
  }
  let n = 0;
  while (n++, n < 3) {
    note("while");
  }
  do {
    n--;
  } while (note("do"), n > 1);
  switch (note("switch"), n) {
    case (note("case"), 1):
      console.log("one");
      break;
    default:
      console.log("other", n);
  }
  for (let k = 0, m = 5; k++, k < m; k++, m--) {
    console.log("for", k, m);
  }
  for (a = 0, b = 3; a < b; a++, b--) {
    console.log("for", a, b);
  }
  for (const v of (note("of"), [1, 2])) {
    console.log("of", v);
  }
  for (const k in (note("in"), { q: 1 })) {
    console.log("in", k);
  }

  // Narrowing: the last operand's test holds after the others.
  let count = 0;
  while ((current = load(count)), current !== null) {
    console.log(current.x, current.y);
    count++;
  }
  let p              ;
  if ((p = load(1), p) && p.y === 2) {
    console.log("narrowed", p.x);
  }
  // The last operand is checked after the others: what they assign narrows it.
  let u                  = 1;
  if ((u = "str", typeof u === "string")) {
    console.log(u.toUpperCase());
  }
  let w                = null;
  console.log((w = "abc", w.length));
  const inf = new Inferred();
  console.log(inf.n + 1, inf.s.toUpperCase(), inf.m.length, defaults(), defaults(1, "zz"));
  // Declarations in a function inside an operand.
  const r = (note("decl"), (() => {
    class K {
      v = 5;
    }
    function inner()         {
      return new K().v;
    }
    return inner();
  })());
  console.log(r);

  // Values that own something, as a value, a receiver, an argument and an operand.
  const xs = [1, 2, 3];
  const ys = (note("ys"), xs);
  ys.push(4);
  const s = (xs.push(5), `s${xs.length}`);
  console.log(xs, s, (note("recv"), xs).length, (note("idx"), xs)[1], xs[(0, 2)]);
  (note("recv"), xs).push(6);
  const pt        = (note("pt"), { x: 1, y: 2 });
  (note("recv"), pt).x = 9;
  console.log(pt, (xs.pop(), xs.pop(), xs), (0, g)(5));
  const text                = (note("text"), xs.length > 100 ? "long" : null);
  const some                  = (1, "str");
  console.log(text, some, typeof (1, "a"), !(1, 0), -(1, 2), (1, 2) + (3, 4));
  const c = new Counter();
  console.log(c.next(), c.next(), c.n);
  const nested = ((1, 2), (3, (4, 5)));
  console.log(nested, a ? (b, 1) : (b, 2), (a, 0) || (b, 7));
  i > 0 && (note("and"), note("and2"), true);
  i > 0 ? (note("then"), i++) : (note("else"), i--);
  try {
    thrown(2);
  } catch (e) {
    console.log(String(e));
  }
  console.log([...gen()], [...yields()]);
  let undef = (note("undef"), undefined);
  console.log(undef, (undef = undefined, 4));
  // A `push` that is the last operand gives nothing as an inferred result, as before `push`
  // gave its length: joined with an arrow giving a string, both drop their values.
  const grows = [(s) => (s.length, xs.push(7)), (s) => s + "!"];
  grows[0]("p");
  grows[1]("q");
  console.log(xs.length);
  console.log(seen.join(" "));
}

main();
console.log(await waits());
console.log(seen.slice(-3).join(" "));
console.log(await updates());
