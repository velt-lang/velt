// Node twin of callback_replaces_text.velt: prints its .out.

class Tree {
  label = "first ".repeat(12);
  names = ["one ".repeat(12), "two ".repeat(12)];
}

const g = new Tree();
let turn = 0;

function direct(tree, words) {
  const before = tree.label;
  const got = words(tree.label);
  return `${before}|${got}|${tree.label}`;
}

function middle(tree, words) {
  return direct(tree, words) + "|" + tree.label.length;
}

function element(tree, words) {
  const got = words(tree.names[0]);
  return `${got}|${tree.names.length}|${tree.names[0] ?? "none"}`;
}

function viaElement(tree, words) {
  return element(tree, words) + tree.names.length;
}

function own(tree, text, words) {
  const r = words(text);
  return `${text}|${r}|${tree.label}`;
}

function two(tree, words) {
  return own(tree, tree.label, words);
}

function replaces(t) {
  turn++;
  g.label = `new ${turn} `.repeat(12);
  const other = "z".repeat(60) + turn;
  return t + other.length;
}

console.log(middle(g, replaces));
console.log(
  middle(g, (t) => {
    g.label = "arrow ".repeat(12);
    return t;
  }),
);
console.log(two(g, replaces));
console.log(
  two(g, (t) => {
    g.label = "again ".repeat(12);
    return t + t.length;
  }),
);
console.log(
  viaElement(g, (t) => {
    g.names[0] = "other ".repeat(12);
    const pad = "q".repeat(50);
    return t + pad.length;
  }),
);

function add(s) {
  s += "!";
  s += "?".repeat(50);
  return s;
}

g.names = ["a ".repeat(20)];
console.log(middle(g, add), viaElement(g, add), two(g, add));
console.log(
  viaElement(g, (t) => {
    g.names.pop();
    const pad = "w".repeat(50);
    return t + pad.length;
  }),
);
