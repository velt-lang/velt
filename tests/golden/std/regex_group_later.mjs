// The Node twin of tests/golden/std/regex_group_later.velt; its .out is what Node 22 prints.
const re = /(\d+)|([a-z]+)|(\s+)/g;

function lex(s) {
  let num = "";
  let last = "z";
  let word = "start";
  let out = "";
  for (const m of s.matchAll(re)) {
    if (word === undefined) {
      out += "[none]";
    } else {
      out += "[" + word + "]";
    }
    num = m[1];
    word = m[2];
    last = m[3];
    if (num !== undefined) {
      out += "n" + num;
    } else if (word !== undefined) {
      out += "w" + word;
    } else {
      out += "s";
    }
    out += last === undefined ? "u" : "d";
  }
  return out + (num ?? "none") + (word ?? "none");
}

console.log(lex("ab 12"));
const mm = /(a)|x/.exec("x") ;

function clos() {
  let c = "c";
  const f = () => {
    c = mm[1];
  };
  f();
  return c === undefined;
}

console.log("closure", clos());

function cond(b) {
  let c = "c";
  if (b) {
    c = mm[1];
  }
  return c ?? "none";
}

console.log("cond", cond(true), cond(false));

function plus() {
  let c = "c";
  c = mm[1];
  c += "x";
  return c;
}

console.log("plus", plus());

function via() {
  let c = "c";
  const g = mm[1];
  c = g;
  return c === undefined;
}

console.log("via", via());

function nul() {
  let c = "c";
  c = mm[1];
  c ??= "set";
  return c;
}

console.log("nullish assign", nul());

function text() {
  let c = "c";
  c = mm[1] ?? "abc";
  return c.length;
}

console.log("text", text());

function back() {
  let c = "c";
  c = mm[1];
  c = "again";
  return c ?? "none";
}

console.log("back", back());

function chain() {
  let a = "a";
  let b = "b";
  a = b = mm[1];
  return `${a} ${b === undefined}`;
}

console.log("chain", chain());

function cap() {
  let c = "c";
  c = mm[1];
  const f = () => c ?? "none";
  return f();
}

console.log("captured", cap());
const show = (s) => (s === undefined ? "U" : `[${s}]`);

async function as1() {
  let c = "c";
  await Promise.resolve();
  c = mm[1];
  await Promise.resolve();
  return c ?? "none";
}

console.log("async", await as1());

function* gen() {
  let c = "c";
  yield c ?? "none";
  c = mm[1];
  yield c ?? "none";
  c = "d";
  yield c ?? "none";
}

console.log("generator", [...gen()].join());

function shadow() {
  let c = "c";
  {
    let c = "inner";
    c = mm[1];
    if (c === undefined) {
      return "inner none " + (outer(c));
    }
  }
  return c;
}

function outer(x) {
  return show(x);
}

console.log("shadow", shadow());

function deep() {
  let c = "c";
  const f = () => {
    const g = () => {
      c = mm[1];
    };
    g();
    return c === undefined;
  };
  const r = f();
  return `${r} ${c === undefined} ${show(c)}`;
}

console.log("deep", deep());

function two() {
  let c = "c";
  const set = (b) => {
    c = b ? mm[1] : "t";
  };
  const get = () => c ?? "none";
  const r = [get()];
  set(true);
  r.push(get());
  set(false);
  r.push(get());
  return r.join();
}

console.log("two closures", two());

function kept() {
  let c = "c";
  return [
    () => c ?? "none",
    () => {
      c = mm[1];
      return "set";
    },
    () => {
      c = "back";
      return "back";
    },
  ];
}

const [get, set, again] = kept();
console.log("escaped", get(), set(), get(), again(), get());

function tried() {
  let c = "c";
  try {
    c = mm[1];
    throw new Error("x");
  } catch {
    return c ?? "none";
  } finally {
    c = "f";
  }
}

console.log("try", tried());

function sw(n) {
  let c = "c";
  switch (n) {
    case 0:
      c = mm[1];
      break;
    case 1:
      c = mm[0];
      break;
    default:
      c = "d";
  }
  return c ?? "none";
}

console.log("switch", sw(0), sw(1), sw(2));

function loops() {
  let c = "0";
  let out = "";
  for (let i = 0; i < 4; i++) {
    out += c === undefined ? "U" : c;
    c = i % 2 === 0 ? mm[1] : "" + i;
  }
  return out;
}

console.log("loop", loops());

function rec(n) {
  let c = "r";
  if (n > 0) {
    c = mm[1];
    return rec(n - 1) + show(c);
  }
  return show(c);
}

console.log("recursion", rec(2));

function inObject() {
  let c = "c";
  c = mm[1];
  const o = { c };
  const l = [c, "z"];
  return JSON.stringify(o) + JSON.stringify(l) + `${c}`;
}

console.log("object", inObject());

function forv() {
  let out = "";
  let n = 0;
  for (let c = "s";; c = mm[1]) {
    n++;
    if (c === undefined || n > 3) {
      break;
    }
    out += c;
  }
  return out;
}

console.log("for update", forv());

function both() {
  let a = "a";
  let b = "b";
  a = mm[1];
  b = a;
  a = "x";
  return show(b) + show(a);
}

console.log("copied", both());

function len() {
  let c = "abc";
  const n = c.length;
  c = mm[1];
  return n + (c?.length ?? 100);
}

console.log("length", len());

function tern() {
  let c = "c";
  c = mm[1];
  return c ? "yes" : "no";
}

console.log("truth", tern(), typeof mm[1]);

function ty() {
  let c = "c";
  c = mm[1];
  return typeof c;
}

console.log("typeof", ty());
var top1 = "t";
top1 = mm[1];
console.log("var", top1 === undefined);

function eq() {
  let c = "c";
  let d = "d";
  c = mm[1];
  d = mm[1];
  return `${c === d} ${c === ""} ${c !== "q"}`;
}

console.log("equal", eq());

function wh() {
  let last = "";
  const re = /(\d)|(\w)/g;
  let m = re.exec("a1b");
  let out = "";
  while (m) {
    last = m[1];
    out += last ?? "-";
    m = re.exec("a1b");
  }
  return out + show(last);
}

console.log("while", wh());
