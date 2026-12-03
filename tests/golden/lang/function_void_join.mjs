// The Node twin of tests/golden/lang/function_void_join.velt (the same program without its types).
const lines           = [];
const numbers           = [];

function note(s        )       {
  lines.push(`note ${s}`);
}

function pick(v         ) {
  if (v) {
    return (s        ) => lines.push(s);
  }
  return (s        ) => {};
}

function pickVoidFirst(v         ) {
  if (v) {
    return (s        ) => {};
  }
  return (s        ) => lines.push(s);
}

function pickNamed(v        ) {
  switch (v) {
    case 0:
      return (s        ) => lines.unshift(s);
    case 1:
      return note;
    default:
      return (s        ) => console.log("logged", s);
  }
}

function add(s        ) {
  return lines.push(s);
}

// Module constants.
const table = [add, note];
const byName = new Map([
  ["add", add],
  ["note", note],
]);
const members = { add, skip: (s        ) => {} };
let latest = (s        ) => lines.push(s);

class Sinks {
  static add(s        ) {
    return lines.push(s);
  }
  static skip(s        ) {}
}

const fromMembers = [members.add, members.skip];
const fromStatics = [Sinks.add, Sinks.skip];
const fromVariables = [latest, members.skip];
const pair = lines.length == 0 ? { run: add } : { run: note };

async function addTask(s        ) {
  await null;
  return lines.push(s);
}

async function noteTask(s        ) {}

async function names(s        ) {
  if (s == "bad") {
    throw new Error("names");
  }
  return [s, `${s}!`];
}

async function check(s        ) {
  if (s == "bad") {
    throw new Error("check");
  }
}

const taskTable = [addTask, noteTask];

async function grow(s        ) {
  return s + "?";
}

async function stop(s        ) {
  console.log("stop", s);
  process.exit(5);
}

function noneP(n        )                {
  lines.push(`none ${n}`);
  return Promise.resolve();
}

async function spin(s        ) {
  while (true) {}
}

function stopSync(s        ) {
  console.log("stop", s);
  process.exit(7);
}

function growSync(s        ) {
  return s + "?";
}

// Functions returned beside one that never ends keep their values.
function pickGrow(c         ) {
  if (c) {
    return stop;
  }
  return grow;
}

function pickGrowLast(c         ) {
  if (c) {
    return grow;
  }
  return stop;
}

function pickSpin(c         ) {
  if (c) {
    return spin;
  }
  return grow;
}

// A value function returned beside a named one giving nothing: their union, as TypeScript's.
function selS(c         ) {
  if (c) {
    return growSync;
  }
  return note;
}

function selS2(c         ) {
  if (c) {
    return note;
  }
  return growSync;
}

function selA(c         ) {
  if (c) {
    return noteTask;
  }
  return grow;
}

function selV(c         ) {
  if (c) {
    return (s        ) => s + "v";
  }
  return note;
}

function selV2(c         ) {
  if (c) {
    return (s        ) => {
      lines.push(s);
    };
  }
  return growSync;
}

// An arrow after a function that gives otherwise: joined, the value dropped.
function selW(c         ) {
  if (c) {
    return growSync;
  }
  return (s        ) => {
    lines.push(s);
  };
}

// Three returns, a named function among them: their union, where it checks as before.
function pick3(i        ) {
  if (i == 0) return noteTask;
  if (i == 1) return grow;
  return async (s        ) => { lines.push(s); };
}

const pickS3 = (i        ) => {
  if (i == 0) return (s        ) => s + "v";
  if (i == 1) return note;
  return (s        ) => s + "w";
};

class Pick3 {
  pick(i        ) {
    if (i == 0) return growSync;
    if (i == 1) return note;
    return (s        ) => s + "m";
  }
}

function pickSync(c         ) {
  if (c) {
    return stopSync;
  }
  return growSync;
}

async function repeated(s        ) {
  return s.repeat(40);
}

async function counted(s        ) {
  return { s, n: s.length };
}

async function tick()                {
  for (let i = 0; i < 5; i++) {
    await null;
    console.log("tick", i);
  }
}

class Logger {
  log                     ;
  constructor(verbose         ) {
    this.log = verbose ? (s) => lines.push(s) : () => {};
  }
  other(verbose         ) {
    return verbose ? (s        ) => this.log(s) : (s        ) => lines.push(s);
  }
}

function choose   (c         , a   , b   )    {
  return c ? a : b;
}

function mixed(c         , xs          ) {
  if (c) {
    return xs.push(1);
  }
  return note("mixed");
}

function falls(c         , xs          ) {
  if (c) {
    return xs.push(2);
  }
  note("falls");
}

async function mixedTask(c         , xs          ) {
  if (c) {
    return xs.push(3);
  }
  return note("task");
}

function pickTask(v         ) {
  if (v) {
    return async (s        ) => lines.push(s);
  }
  return async (s        ) => {};
}

function main()       {
  const verbose = lines.length == 0;
  const log = verbose ? (s        ) => lines.push(s) : (s        ) => {};
  log("a");
  const quiet = verbose ? (s        ) => {} : (s        ) => lines.push(s);
  quiet("no");
  const front = verbose ? (s        ) => lines.unshift(s) : (s        ) => note(s);
  front("b");
  const nested =
    !verbose
      ? (s        ) => lines.push(s)
      : lines.length > 9 ? (s        ) => note(s) : (s        ) => {};
  nested("no");
  const named = verbose ? (s        ) => lines.push(s) : note;
  named("c");
  const named2 = verbose ? note : (s        ) => lines.push(s);
  named2("d");

  const fs = [(s        ) => lines.push(s), (s        ) => {}];
  fs[0]("e");
  fs[1]("no");
  const gs = [note, (s        ) => lines.push(s), (s        ) => console.log("print", s)];
  for (const g of gs) {
    g("f");
  }
  const hs = [(s        ) => lines.push(s), note];
  hs.forEach((h) => h("g"));
  const ts = [(n        ) => n > 1, (n        ) => {}];
  ts[0](1);

  pick(true)("h");
  pick(false)("no");
  pickVoidFirst(false)("i");
  pickVoidFirst(true)("no");
  for (let i = 0; i < 3; i++) {
    pickNamed(i)(`j${i}`);
  }
  const l = new Logger(true);
  l.log("k");
  l.other(true)("l");
  l.other(false)("m");
  new Logger(false).log("no");

  // One type argument, one position of tuples, one property of objects.
  choose(true, (s        ) => lines.push(s), (s        ) => {})("n");
  choose(false, (s        ) => lines.push(s), note)("o");
  const m = new Map([
    ["push", (s        ) => lines.push(s)],
    ["skip", (s        ) => {}],
    ["note", (s        ) => note(s)],
  ]);
  for (const [k, f] of m) {
    f(k);
  }
  const handlers = [
    { name: "p", run: (s        ) => lines.push(s) },
    { name: "q", run: (s        ) => {} },
  ];
  for (const h of handlers) {
    h.run(h.name);
  }
  const o = verbose ? { run: (s        ) => lines.push(s) } : { run: (s        ) => {} };
  o.run("r");

  // Named functions in the same places.
  for (const f of table) {
    f("module");
  }
  byName.get("add") ("map");
  latest = (s) => lines.length;
  for (const fs of [fromMembers, fromStatics, fromVariables]) {
    fs[0]("member");
    fs[1]("no");
  }
  pair.run("pair");
  const add = (s        ) => lines.push(s);
  const run = (s        ) => {};
  const o2 = verbose ? { run: add } : { run };
  o2.run("s");
  const handlers2 = [
    { name: "t", run },
    { name: "u", run: add },
    { name: "v", run: note },
  ];
  for (const h of handlers2) {
    h.run(h.name);
  }
  const m2 = new Map([
    ["w", add],
    ["x", run],
    ["y", (s        ) => note(s)],
  ]);
  for (const [k, f] of m2) {
    f(k);
  }
  const fields = { add, run };
  const gs2 = [fields.run, fields.add];
  gs2[1]("z");
  const typed = [(s        )         => lines.push(s), (s        )       => {}];
  typed[0]("aa");
  console.log(lines.push("ab") > 0);

  // An arrow that never ends gives `never`, not `void`: the value stays.
  const parse = verbose ? (s        ) => s.length : (s        ) => { process.exit(2); };
  const steps = [(s        ) => s.length, (s        ) => { lines.push(s); process.exit(3); }];
  console.log(parse("abc"), steps[0]("abcd"));

  // A value beside `void`.
  const either = (n        ) => (n > 0 ? numbers.push(n) : note("neg"));
  either(5);
  either(-5);
  for (const c of [true, false]) {
    mixed(c, numbers);
    falls(c, numbers);
  }
  console.log(numbers);
  numbers.length = 0;

  // Where both give a value, the value stays.
  const value = verbose ? (n        ) => numbers.push(n) : (n        ) => numbers.length;
  console.log(value(1), value(2) + 1);
  const values = [(n        ) => numbers.push(n), (n        ) => n * 2];
  console.log(values[0](3), values[1](4));
  console.log(lines.join(","), numbers);
}

async function tasks()                {
  const c = lines.length > 0;
  const f = c ? async (s        ) => lines.push(s) : async (s        ) => {};
  await f("async");
  const fs = [async (s        ) => lines.push(s), async (s        ) => note(s)];
  for (const g of fs) {
    await g("task");
  }
  await pickTask(true)("picked");
  await pickTask(false)("no");
  // Async functions by name: the result is dropped, each settles when Node's does.
  const ticks = tick();
  const named = [addTask, noteTask];
  for (const g of named) {
    await g("named");
    console.log("settled");
  }
  await ticks;
  for (const g of taskTable) {
    await g("table");
  }
  await (c ? { run: addTask } : { run: noteTask }).run("object");
  const q = c ? names : check;
  await q("fine");
  try {
    await q("bad");
  } catch (e) {
    console.log(String(e));
  }
  // A string and an object dropped by the promise of nothing, through both branches.
  for (let i = 0; i < 6; i++) {
    const g = i % 2 == 0 ? repeated : noteTask;
    await g(`r${i}`);
    const k = i % 3 == 0 ? counted : noteTask;
    await k(`c${i}`);
  }
  const load = c ? (n        ) => Promise.resolve(n) : (n        ) => Promise.resolve();
  await load(1);
  const asyncs = [async (s        ) => s + "!", async (s        ) => ({ s }), async (s        ) => {}];
  for (const h of asyncs) {
    await h("x");
  }
  // An async function that never ends gives a promise of `never`: the value stays.
  const grown = c ? async (s        ) => s + "!" : async (s        ) => { process.exit(4); };
  const g1 = await grown("a");
  const grownNamed = c ? grow : stop;
  const g2 = await grownNamed("b");
  const grownArray = [async (s        ) => s.length, async (s        ) => { process.exit(6); }];
  console.log(g1, typeof g1, g2, typeof g2, await grownArray[0]("abcd"));
  // A promise of a value after a function giving a promise of nothing.
  const after = c ? noneP : (n        ) => Promise.resolve(n + 1);
  await after(1);
  const afterNamed = [noteTask, (s        ) => Promise.resolve(`t${s}`)];
  for (const f of afterNamed) {
    await f("2");
  }
  const afterArrow = [async (n        ) => {}, (n        ) => Promise.resolve(n + 1)];
  for (const f of afterArrow) {
    await f(3);
  }
  const afterTernary = c ? async (n        ) => {} : (n        ) => Promise.resolve(n + 1);
  await afterTernary(4);
  const afterUntyped = c ? noneP : (n) => Promise.resolve(n + 1);
  await afterUntyped(5);
  const untypedValue = c ? note : (s) => lines.push(s);
  untypedValue("uv");
  // The one that never ends first.
  const grownFirst = !c ? async (s        ) => { process.exit(4); } : async (s        ) => s + "!";
  const g3 = await grownFirst("b");
  const firstArray = [async (s        ) => { process.exit(6); }, async (s        ) => s.length];
  const syncFirst = !c ? (s        ) => { process.exit(2); } : (s        ) => s.length;
  console.log(g3, typeof g3, await firstArray[1]("abcde"), syncFirst("abc"));
  console.log(await pickGrow(!c)("a"), await pickGrowLast(c)("b"), await pickSpin(!c)("c"));
  console.log(pickSync(!c)("s"));
  // Two named async functions, one giving nothing: a promise of an optional value.
  const loadNamed = c ? noteTask : grow;
  const n1 = await loadNamed("n");
  const loadNamed2 = !c ? grow : noteTask;
  const n2 = await loadNamed2("m");
  const loadNamed3 = c ? grow : noteTask;
  console.log(n1, typeof n1, n2, typeof n2, await loadNamed3("k"));
  const r1 = selS(true)("a");
  const r2 = selS2(false)("b");
  const r3 = await selA(false)("c");
  const r4 = selV(true)("d");
  const r5 = selV2(false)("e");
  console.log(r1, r2, r3, r4, r5);
  selW(true)("w1");
  selW(false)("w2");
  const t0 = await pick3(1)("a");
  const t1 = pickS3(2)("b");
  const t2 = new Pick3().pick(2)("c");
  console.log(t0, t1, t2);
  // An arrow, then a named function, in `?:`: a promise of an optional value.
  const fa = c ? async (s        ) => s + "v" : noteTask;
  const ra = await fa("f");
  const fb = !c ? async (s        ) => { lines.push(s); } : grow;
  const rb = await fb("g");
  const fc = c ? (s        ) => Promise.resolve(s + "p") : noteTask;
  const rc = await fc("h");
  console.log(ra, rb, rc);
  // The other order: the value is dropped.
  const fd = !c ? noteTask : async (s        ) => s + "v";
  await fd("i");
  const fe = c ? grow : async (s        ) => { lines.push(s); };
  await fe("j");
  await mixedTask(true, numbers);
  await mixedTask(false, numbers);
  console.log(lines.slice(-5).join(","), numbers);
}

main();
await tasks();
