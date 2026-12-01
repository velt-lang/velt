// The Node twin of tests/golden/lang/dropped_branches.velt (the same program without its types).
class Res {
  name        ;
  next             = null;
  constructor(name        ) {
    this.name = name;
  }
  close()       {
    console.log("close", this.name);
  }
  size()         {
    return this.name.length;
  }
}

class Base {
  tag = "base";
}

class Derived extends Base {
  constructor(loud         ) {
    super();
    loud && console.log("loud", this.tag);
    loud ? (this.tag = "derived") : this.quiet();
  }
  quiet()       {
    this.tag = "quiet";
  }
}

function fail(s        )        {
  throw new Error(s);
}

function pick(c         )         {
  c ? console.log("picked") : fail("not picked");
  return "done";
}

function need(x               )         {
  x ?? fail("null");
  x || fail("empty");
  return x ? x.length : 0;
}

function shape(x                        )       {
  typeof x === "string" && console.log(x.length, x.toUpperCase());
  typeof x === "number" ? console.log(x + 1) : x === null || console.log(x.trim());
  x !== null && typeof x !== "string" && console.log(x.toFixed(1));
}

function* gen(c         )                    {
  c ? yield 1 : yield 2;
  c && (yield 3);
  c || (yield 4);
}

async function later(s        )                  {
  await null;
  console.log("later", s);
  return s.length;
}

async function waits(c         )                {
  c && (await later("and"));
  c || (await later("or"));
  c ? await later("then") : await later("else");
  (await later("cond")) > 3 && console.log("long");
}

function main()       {
  const r             = new Res("a");
  const none             = r.size() > 9 ? new Res("z") : null;
  r && r.close();
  none && none.close();
  none || console.log("none");
  r && r.size() > 0 && r.close();
  (r && none) || console.log("neither");
  none ? none.close() : r.next ? r.next.size() : console.log("no next");
  r.next || (r.next = new Res("b"));
  r.next && r.next.close();
  console.log(r.next?.name);

  let n = 0;
  let log           = [];
  n == 0 && n++;
  n == 0 || (n += 10);
  n > 5 ? n-- : ++n;
  n && log.push("n");
  n || log.push("zero");
  (n > 3) && ((log.push("a")) || log.push("b"));
  !(n > 3) || log.push("c");
  console.log(n, log);

  // Assignments in a branch, seen after it.
  let s                = log.length > 0 ? "s" : null;
  s === null || (s = null);
  console.log(s);
  let y                    ;
  n > 0 && (y = "set");
  console.log(y);
  y === undefined && (y = "never");
  console.log(y.length);

  // `??`.
  const m                     = n > 100 ? "m" : undefined;
  m ?? console.log("nullish");
  m ?? log.push("pushed");
  log[0] ?? console.log("never");
  r.next?.next ?? (m ?? console.log("inner"));
  const dyn      = null;
  dyn ?? console.log("any");
  let found             = r.size() > 9 ? r : null;
  found ?? (found = new Res("c"));
  found.close();
  console.log(log);

  // Evaluated once, in order.
  const seen           = [];
  const t = (k        , v         )          => {
    seen.push(k);
    return v;
  };
  t("1", true) && t("2", false) && t("3", true);
  t("4", false) || t("5", true) || t("6", true);
  t("7", true) ? t("8", true) && t("9", true) : t("10", true);
  (t("11", false) && t("12", true)) || t("13", true);
  t("14", true) && (t("15", false) || t("16", true));
  console.log(seen.join(" "));

  // Truthy conditions of other types.
  const str = "x";
  const zero = seen.length - seen.length;
  str && console.log("str");
  zero && console.log("zero");
  zero || console.log("not zero");
  seen && console.log("array");
  log.length && console.log("length");

  // Callbacks typed `void`, loop updates, `void`.
  const each = (f                     )       => {
    f(0);
    f(1);
  };
  each((x) => x && console.log("x", x));
  each((x) => (x ? console.log("one") : seen.length));
  each((x) => {
    return x > 0 ? console.log("returned") : undefined;
  });
  for (let i = 0; i < 3; i == 1 ? (i += 2) : i++) console.log("i", i);
  for (let i = 0; i < 2; i++, i == 1 && console.log("update")) {}
  void (n && console.log("void"));
  if (n) n > 1 && console.log("if");
  else n || console.log("else");
  for (const k of seen) k === "16" || k === "13" ? console.log("k", k) : 0;

  // Branches that end the function.
  console.log(pick(true));
  try {
    pick(false);
  } catch (e) {
    console.log(String(e));
  }
  console.log(need("four"));
  for (const v of [null, ""]) {
    try {
      need(v);
    } catch (e) {
      console.log(String(e));
    }
  }
  shape("str ");
  shape(4);
  shape(null);
  console.log(new Derived(true).tag, new Derived(false).tag);
  console.log([...gen(true)], [...gen(false)]);
}

main();
await waits(true);
await waits(false);
