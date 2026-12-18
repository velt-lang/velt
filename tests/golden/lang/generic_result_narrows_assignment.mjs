function make(f) {
  return f();
}

class Slot {
  name;
}

function reuse(m, k) {
  let v = m.get(k);
  if (v === undefined) {
    v = make(() => "made");
  }
  return v.length;
}

function reuseBlock(m, k) {
  let v = m.get(k);
  if (v === undefined) {
    v = make(() => {
      const s = k + "!";
      return s.toUpperCase();
    });
  }
  return v.toLowerCase();
}

function maybe(m, k) {
  let v = m.get(k);
  if (v === undefined) {
    v = make(() => m.get(k + "x"));
  }
  return v === undefined ? "none" : v;
}

function main() {
  const m = new Map();
  m.set("a", "kept");
  m.set("bx", "other");
  console.log(reuse(m, "a"), reuse(m, "b"));
  console.log(reuseBlock(m, "a"), reuseBlock(m, "b"));
  console.log(maybe(m, "a"), maybe(m, "b"), maybe(m, "c"));
  const typed = make(() => "typed");
  console.log(typed);
  const s = new Slot();
  s.name = make(() => "field");
  console.log(s.name.length);
}

main();
