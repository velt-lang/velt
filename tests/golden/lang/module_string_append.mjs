// Node twin of module_string_append.velt: the same program with its types removed.
let s = "";
let log = "";
let count = 0;

// A field of a module-level object appends in place too.
class State {
  text = "";
}
let state = new State();

function swapState() {
  state = new State();
  state.text = "[new]";
  return "s";
}

function bump() {
  count++;
  s = "[replaced]";
  return "f";
}

function grow() {
  s += "<inner>";
  return "g";
}

function fails() {
  throw new Error("boom");
}

const reader = () => s.length;

async function later(n) {
  for (let i = 0; i < n; i++) {
    await null;
    log += `a${i}`;
  }
}

function main() {
  for (let i = 0; i < 100000; i++) {
    s += "0123456789";
  }
  console.log(s.length, reader(), s.slice(0, 12));
  s = "x";
  s += s;
  s = s + s + "!";
  s = `${s}${s.length}`;
  console.log(s);
  s = "a";
  s += bump();
  console.log(s, count);
  s = "b";
  s += grow();
  console.log(s);
  s = "c";
  try {
    s += fails();
  } catch (e) {
    console.log("caught", e.message, s);
  }
  s = "d";
  s += `-${count}-${reader()}`;
  console.log(s);
  for (let i = 0; i < 50000; i++) {
    state.text += "xy";
  }
  console.log(state.text.length);
  state.text = "t";
  state.text += state.text + swapState();
  console.log(state.text);
  later(3).then(() => console.log(log));
  log += "sync;";
}
main();
