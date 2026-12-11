// A replacer that reads the local variable being written, captured by the arrow (#3943): the walk
// only lends the value and the replacer, so the arrow need not own what it captures. Returning
// the value again inside itself is Node's circular-structure `TypeError`.
class Tree {
  name;
  kids = [];
  constructor(n) {
    this.name = n;
  }
}

function tryIt(label, f) {
  try {
    console.log(label, f());
  } catch (e) {
    // Velt's depth `RangeError` explains itself after Node's text: the name is enough here.
    const err = e;
    console.log(label, err.name, err.name == "RangeError" ? "" : err.message.split("\n")[0]);
  }
}

function readsIt() {
  const root = new Tree("root");
  root.kids.push(new Tree("leaf"));
  return JSON.stringify(root, (k, v) => (k === "name" ? `${v}/${root.kids.length}` : v));
}

function typed() {
  const root = new Tree("root");
  return JSON.stringify(root, (k, v) =>
    k === "name" ? root.name.length : v,
  );
}

function spaced() {
  const root = new Tree("r");
  return JSON.stringify(root, (k, v) => (k === "kids" ? root.name : v), 2);
}

function stored() {
  const root = new Tree("r");
  const r = (k, v) => (k === "name" ? root.kids.length : v);
  return JSON.stringify(root, r);
}

function nested() {
  const root = new Tree("outer");
  return JSON.stringify(root, (k, v) => {
    if (k !== "kids") {
      return v;
    }
    try {
      return JSON.stringify(root, (k2, v2) => (k2 === "kids" ? undefined : v2));
    } catch (e) {
      return "failed";
    }
  });
}

// A replacer of type `Function` (called with the holder as `this`) whose call writes the value
// it is inside again, through another walk of its own.
const top = new Tree("top");
function againThis(k, v) {
  if (k !== "kids") {
    return v;
  }
  try {
    return JSON.stringify(top, (k2, v2) => (k2 === "kids" ? undefined : v2));
  } catch (e) {
    return "failed";
  }
}

function cycles() {
  const root = new Tree("root");
  root.kids.push(new Tree("kid"));
  const rec = { a: 1 };
  const arr = [1, 2];
  const link = { name: "n", next: null };
  tryIt("class", () => JSON.stringify(root, (k, v) => (k === "kids" ? { up: root } : v)));
  tryIt("record", () => JSON.stringify(rec, (k, v) => (k === "a" ? { back: rec } : v)));
  tryIt("array", () => JSON.stringify(arr, (k, v) => (k === "0" ? [arr] : v)));
  tryIt("iface", () => JSON.stringify(link, (k, v) => (k === "next" ? { deep: { n: link } } : v)));
  tryIt("self", () => JSON.stringify(root, (k, v) => (k === "name" ? root.kids[0] : v)));
}

function main() {
  console.log(readsIt());
  console.log(typed());
  console.log(spaced());
  console.log(stored());
  console.log(nested());
  console.log(JSON.stringify(top, againThis));
  cycles();
}

main();
