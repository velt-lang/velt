
class Box {
  label;
  constructor(label) {
    this.label = label;
  }
}

function f() {
  return 2;
}

function maybe(k) {
  return k === "" ? null : k + "!";
}

function main() {
  const m = new Map ([["a", 1]]);
  const v = m.get("a");
  console.log(v + (f()));
  const s = maybe("hi");
  console.log(s.length, s);
  const boxes = new Map ([["b", new Box("bx")]]);
  const b = boxes.get("b");
  console.log(b.label);
  const kept = "x";
  const t = kept;
  console.log(t, kept);
  const arr = [1, 2];
  console.log((arr).length);
  console.log((m.get("a")) * 10);
}

main();
