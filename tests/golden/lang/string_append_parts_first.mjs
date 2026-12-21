// Node twin of string_append_parts_first.velt: the same program with its types removed.

class Out {
  text = "";
}

class Holder {
  inner = new Out();
  label = "h";
}

let mod = "";
let holder = new Holder();
let shared = new Out();

function esc(s) {
  if (s == "!") {
    throw new Error("bad text");
  }
  return s.replace("<", "&lt;");
}

/** Part `at` of a text that throws at part `bad`. */
function part(at, bad) {
  if (at == bad) {
    throw new Error(`part ${at}`);
  }
  return `p${at}`;
}

function num(n) {
  if (n < 0) {
    throw new Error("negative");
  }
  return n * 1.5;
}

function grow() {
  mod += "[grown]";
  return "g";
}

function replaceMod() {
  mod = "[replaced]";
  return "r";
}

function swapInner() {
  holder.inner = new Out();
  holder.inner.text = "[new inner]";
  return "s";
}

function fillShared() {
  shared.text = "[filled]";
  return "f";
}

function local() {
  let s = "start";
  s += "<" + esc("a<b") + ">" + num(2) + true + "" + `${7}|${esc("c")}`;
  console.log(s);
  for (let bad = 0; bad < 4; bad++) {
    try {
      s += part(0, bad) + "-" + part(1, bad) + "-" + part(2, bad);
    } catch (e) {
      console.log(`local throws at ${bad}: ${s}`);
    }
  }
  console.log(s);
  try {
    s += "x" + num(-1) + "y";
  } catch (e) {
    console.log(`number throws: ${s}`);
  }
  s += num(4) + ":" + false;
  console.log(s);
  let t = "";
  for (let i = 0; i < 50; i++) {
    t += esc(`${i}`) + "," + (i % 7 == 0) + ";";
  }
  console.log(t.length, t.slice(0, 40));
  // The parts read the target variable.
  let u = "u";
  u += esc("<") + u + u.length;
  u += num(1) + u;
  console.log(u);
  // The target alone, in one piece, and read by a part that chooses.
  u = "ab";
  for (let i = 0; i < 4; i++) {
    u += u;
  }
  u += u + esc("<") + u;
  console.log(u.length, u);
  let v = "v";
  for (let i = 0; i < 3; i++) {
    v += esc(`${i}`) + (i > 0 ? v : "-") + i;
  }
  console.log(v);
}

function fields() {
  const o = new Out();
  const h = new Holder();
  for (let bad = 0; bad < 4; bad++) {
    try {
      o.text += part(0, bad) + "." + part(1, bad) + "." + part(2, bad) + "|";
      h.inner.text += part(0, bad) + part(1, bad) + num(bad) + "|";
    } catch (e) {
      console.log(`field throws at ${bad}: [${o.text}] / [${h.inner.text}]`);
    }
  }
  console.log(o.text);
  console.log(h.inner.text);
  // The parts read the target field.
  o.text = "ab";
  o.text += esc("<") + o.text + o.text.length;
  console.log(o.text);
  // Through another variable that holds the same object.
  const same = [o];
  o.text += esc("<") + same[0].text + "|" + num(2) + same[0].text;
  console.log(o.text);
  o.text += o.text;
  console.log(o.text);
  shared.text = "old";
  shared.text += fillShared() + shared.text + "!";
  console.log(shared.text);
}

function moduleLet() {
  mod = "m";
  mod += grow() + mod + "|" + esc("<") + 3;
  console.log(mod);
  mod += replaceMod() + mod + "";
  console.log(mod);
  for (let bad = 0; bad < 4; bad++) {
    try {
      mod += part(0, bad) + grow() + part(1, bad) + part(2, bad);
    } catch (e) {
      console.log(`module throws at ${bad}: ${mod}`);
    }
  }
  console.log(mod);
}

function replacedHolder() {
  holder.inner.text = "old";
  const before = holder.inner;
  holder.inner.text += swapInner() + "|" + esc("<") + 1;
  console.log(before.text, "/", holder.inner.text);
  holder.label += swapInner() + holder.label + true;
  console.log(holder.label);
}

let xs = [];
let at = 0;

function growFirst() {
  xs[0] += "[grown]";
  return "g";
}

function pushOne() {
  xs.push("[pushed]");
  return "p";
}

function shiftOne() {
  xs.shift();
  return "s";
}

function next() {
  at++;
  return at;
}

/** Element targets: the text grows, extends or shifts the array, or throws. */
function elements() {
  xs = ["a", "b"];
  xs[0] += growFirst() + "|" + xs[0] + 1.5;
  console.log(xs.join(","));
  xs[1] += pushOne() + xs[1] + xs.length + true;
  console.log(xs.join(","));
  xs[1] += shiftOne() + "|" + xs[1] + esc("<");
  console.log(xs.join(","));
  at = 0;
  xs[at] += next() + "|" + xs[at] + at;
  console.log(xs.join(","), at);
  const parts = ["x", "y"];
  for (let bad = 0; bad < 4; bad++) {
    try {
      parts[1] += part(0, bad) + "." + part(1, bad) + parts[0] + part(2, bad) + bad;
    } catch (e) {
      console.log(`element throws at ${bad}: ${parts.join(",")}`);
    }
  }
  console.log(parts.join(","));
}

local();
fields();
moduleLet();
replacedHolder();
elements();
