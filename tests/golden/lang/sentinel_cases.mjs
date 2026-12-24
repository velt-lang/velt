// Node twin of sentinel_cases.velt.
class Item {
  constructor(n) {
    this.n = n;
  }
  n;
}
function pick(v) {
  switch (v) {
    case false:
      return "false";
    case null:
      return "null";
    case -1:
      return "minus one";
    default:
      return "node";
  }
}
function which(i, last) {
  switch (i) {
    case void 0:
      return "none";
    case last:
      return "last";
    default:
      return `item ${i.n}`;
  }
}
function level(n) {
  switch (n) {
    case true:
      return "true";
    case 1:
      return "one";
    default:
      return String(n);
  }
}
function any(x) {
  switch (x) {
    case false:
      return "false";
    case "a":
      return "a";
    default:
      return "other";
  }
}
const node = { type: "p", key: null };
const item = new Item(4);
console.log(pick(node), pick(null), which(item, item), which(new Item(5), item));
console.log(level(1), level("x"), level(2), any(false), any("a"), any(node), any(0));
console.log(node === -1, item !== -2.5);
const text = "p";
const flag = node.key === null;
const counts = { n: 3 };
console.log(node === text, node !== flag);
console.log(counts.n === node, [1] === counts.n);
const held = "p";
console.log(held === text, held === counts.n);

// The value switched on is still its owner's after the comparisons.
class P {
  constructor(a) {
    this.a = a;
  }
}

function twice(v) {
  switch (v) {
    case null:
      return "null";
    case undefined:
      return "undefined";
    case text:
      return "text";
    default:
      return "d" + v.a;
  }
}

const kept = new P("zz".repeat(20));
console.log(twice(kept), twice(kept), kept.a.length);

// A variable that may be null, or is one of some literals.
const maybe = counts.n > 2 ? "p" : null;
const side = counts.n > 2 ? "left" : "right";
const size = 1;
console.log(kept === maybe, kept !== side);
console.log(kept === size, held === maybe);
