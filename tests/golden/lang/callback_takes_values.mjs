// Node twin of callback_takes_values.velt: prints its .out.

class Tree {
  names = ["a", "b", "c"];
  count = 1;
  label = "L";
  at(n) {
    return this.names[n % 3];
  }
}

class Check {
           found = [1, 2];
           tree = new Tree();
}

function quoted(s) {
  return `"${s}"`;
}

function scalar(tree, n, words) {
  return words(tree.at(n));
}

function printed(tree, n, words) {
  return scalar(tree, n, words);
}

function one(n, check) {
  return printed(check.tree, n, quoted);
}

const check = new Check();
for (const f of check.found) {
  console.log(one(f, check), check.found.length);
}

function beside(tree, n, words) {
  const first = () => tree.at(0);
  return scalar(tree, n, words) + first();
}

function held(n, check) {
  return beside(check.tree, n, quoted);
}

for (const f of check.found) {
  console.log(held(f, check));
}

function kinds(
  tree,
  a,
  b,
  c,
) {
  return a(null) + b(tree.count) + c("x");
}

function all(check) {
  return kinds(check.tree, (t) => t ?? "none", (t) => `${t}`, (t) => t + t);
}

function given (tree, v, f) {
  return f(v) + tree.label;
}

for (const f of check.found) {
  console.log(all(check), given(check.tree, "s", (t) => t + f));
}

function seen(tree, n, words) {
  let sum = 0;
  for (let i = 0; i < 3; i++) {
    sum += tree.count;
    const w = words(tree.at(n));
    sum += tree.count + tree.names.length + tree.label.length + w.length;
  }
  return `${sum} ${tree.count} ${tree.label}`;
}

const g = new Check();

class Box {
  words = (t) => {
    g.tree.count++;
    g.tree.label += "y";
    return t;
  };
  all = [
    (t) => {
      g.tree.names.push(t);
      return t + t;
    },
  ];
}

const box = new Box();
console.log(seen(g.tree, 1, box.words), seen(g.tree, 2, box.all[0]), g.tree.names.length);

class Louder {
  words(t) {
    g.tree.count += 3;
    g.tree.label += "s";
    return t;
  }
}

function through(tree, s) {
  return seen(tree, 1, (t) => s.words(t));
}

console.log(through(g.tree, new Louder()), g.tree.count);

async function later(tree, words) {
  const before = tree.count;
  await null;
  const w = words(tree.at(1));
  const now = tree.count;
  await null;
  return `${before} ${now} ${tree.count} ${w} ${tree.names.length}`;
}

console.log(await later(g.tree, box.words));

function name(tree, f) {
  return `${f(tree.label)},${tree.label},${f(tree.names[0])},${tree.names[0]}`;
}

const t = new Tree();
console.log(
  name(t, (s) => {
    s += "!";
    s += "?".repeat(30);
    return s;
  }),
  t.label,
  t.names[0],
);
