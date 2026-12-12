// The Node twin of tests/golden/std/json_replacer_any_values.velt.
class Tree {
  name;
  kids = [];
  extra = null;
  constructor(n) {
    this.name = n;
  }
}

class Holder {
  constructor(l) {
    this.list = l;
  }
  clear() {
    this.list.length = 0;
  }
}

class User {
  constructor(n, p) {
    this.name = n;
    this.password = p;
  }
}

function describe(k, v) {
  const name = typeof v === "object" && v !== null && typeof v.name === "string" ? `${v.name}` : "-";
  const json = v === undefined ? "-" : `${JSON.stringify(v)}`;
  console.log(
    `${k === "" ? "(root)" : k}: typeof=${typeof v} null=${v === null} undef=${v === undefined} name=${name} json=${json}`,
  );
}

function typed() {
  const root = new Tree("r");
  root.kids.push(new Tree("a"));
  root.kids.push(new Tree("b"));
  const h = new Holder(root.kids);
  return JSON.stringify(root, (k, v) => {
    describe(k, v);
    if (k === "0") {
      h.clear();
    }
    return v;
  });
}

function dynamic() {
  const root = new Tree("r");
  root.kids.push(new Tree("a"));
  root.kids.push(new Tree("b"));
  const h = new Holder(root.kids);
  const box = root;
  return JSON.stringify(box, (k, v) => {
    describe(k, v);
    if (k === "0") {
      h.clear();
    }
    return v;
  });
}

function hidden() {
  const users = [new User("ann", "secret"), new User("bob", "hunter2")];
  return JSON.stringify(users, (k, v) => {
    if (v !== null && typeof v === "object" && v.password !== undefined) {
      return { name: v.name, password: "***" };
    }
    return v;
  });
}

class Bag {
  items = [];
}

function kept() {
  const bag = new Bag();
  const write = () => {
    const t = new Tree("t");
    t.kids.push(new Tree("k"));
    return JSON.stringify(t, (k, v) => {
      bag.items.push(v);
      return v;
    });
  };
  console.log(write());
  for (const x of bag.items) {
    console.log(`kept ${JSON.stringify(x)}`);
  }
  const kid = bag.items[3];
  kid.name = "renamed";
  console.log(`changed ${JSON.stringify(bag.items[3])}`);
}

function cells() {
  const box = { n: 2.5, s: "t", b: true, xs: [1, 2] };
  return JSON.stringify(box, (k, v) => {
    console.log(`cell ${k === "" ? "(root)" : k}: ${typeof v}`);
    return v;
  });
}

function data() {
  const j = JSON.parse(`{"a":[1,"two",true,null],"b":{"c":3}}`);
  return JSON.stringify(j, (k, v) => {
    describe(k, v);
    return typeof v === "number" ? v * 10 : v;
  });
}

console.log(typed());
console.log(dynamic());
console.log(hidden());
kept();
console.log(cells());
console.log(data());
