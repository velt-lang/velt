// A replacer that changes the value being written through another object holding part of it
// (#3943): the walk reads each member when it reaches it, as Node does. An array's length is
// read once: an element taken away meanwhile is `undefined` to the replacer and `null` in the
// text (it panicked with an index out of bounds), and one added is not written. A record's keys
// are those it had when its walk began: one taken away is left out, a value changed is written
// as it is then. A member renamed through its own variable is written with its new name.
class Tree {
  name;
  kids = [];
  constructor(n) {
    this.name = n;
  }
}

class Holder {
  list;
  constructor(l) {
    this.list = l;
  }
  clear() {
    this.list.length = 0;
  }
}

class Names {
  name;
  tags = [];
  grid = [];
  data = {};
  pair = ["p", 1];
  constructor(n) {
    this.name = n;
  }
}

class TagsHolder {
  tags;
  grid;
  data;
  pair;
  constructor(n) {
    this.tags = n.tags;
    this.grid = n.grid;
    this.data = n.data;
    this.pair = n.pair;
  }
}

function viaField() {
  const root = new Tree("r");
  root.kids.push(new Tree("a"));
  root.kids.push(new Tree("b"));
  root.kids.push(new Tree("c"));
  const h = new Holder(root.kids);
  return JSON.stringify(root, (k, v) => {
    if (k === "0") {
      h.clear();
    }
    return v;
  });
}

function typedReplacer() {
  const root = new Tree("r");
  root.kids.push(new Tree("a"));
  root.kids.push(new Tree("b"));
  const h = new Holder(root.kids);
  return JSON.stringify(root, (k, v) => {
    if (k === "0") {
      h.clear();
    }
    return v;
  });
}

function kidRenamed() {
  const root = new Tree("r");
  const kid = new Tree("a");
  root.kids.push(kid);
  root.kids.push(new Tree("b"));
  return JSON.stringify(root, (k, v) => {
    if (k === "kids") {
      kid.name = "changed";
    }
    return v;
  });
}

function tagsCleared() {
  const n = new Names("n");
  n.tags.push("a");
  n.tags.push("b");
  n.tags.push("c");
  const h = new TagsHolder(n);
  return JSON.stringify(n, (k, v) => {
    if (k === "0") {
      h.tags.length = 0;
    }
    return v;
  });
}

function tagsChanged() {
  const n = new Names("n");
  n.tags.push("a");
  n.tags.push("b");
  const h = new TagsHolder(n);
  return JSON.stringify(n, (k, v) => {
    if (k === "name") {
      h.tags[1] = "z";
      h.pair[1] = 2;
      h.data["late"] = 9;
    }
    return v;
  });
}

function gridChanged() {
  const n = new Names("n");
  n.grid.push([1, 2]);
  n.grid.push([3, 4]);
  const h = new TagsHolder(n);
  return JSON.stringify(n, (k, v) => {
    if (k === "0" && typeof v !== "number") {
      h.grid[1].length = 0;
      h.grid[0][1] = 7;
    }
    return v;
  });
}

function recordDeleted() {
  const n = new Names("n");
  n.data["a"] = 1;
  n.data["b"] = 2;
  n.data["c"] = 3;
  const h = new TagsHolder(n);
  return JSON.stringify(n, (k, v) => {
    if (k === "a") {
      delete h.data["b"];
      h.data["c"] = 30;
    }
    return v;
  });
}

function grows() {
  const n = new Names("n");
  n.tags.push("a");
  const h = new TagsHolder(n);
  return JSON.stringify(n, (k, v) => {
    if (k === "0") {
      h.tags.push("more");
    }
    return v;
  });
}

class ItemHolder {
  list;
  constructor(l) {
    this.list = l;
  }
}

class Kid {
  name;
  constructor(n) {
    this.name = n;
  }
  toJSON() {
    return this.name;
  }
}

class KidHolder {
  list;
  constructor(l) {
    this.list = l;
  }
}

// The same through `any`: the array is the value written, or an object literal's member whose
// elements have a `toJSON`.
function anyTop() {
  const arr = ["x", "y", "z"];
  const h = new ItemHolder(arr);
  const top = arr;
  return JSON.stringify(top, (k, v) => {
    if (k === "0") {
      h.list.length = 0;
    }
    return v;
  });
}

function anyKids() {
  const list = [new Kid("a"), new Kid("b"), new Kid("c")];
  const h = new KidHolder(list);
  const box = { list: list };
  return JSON.stringify(box, (k, v) => {
    if (k === "0") {
      h.list.length = 0;
    }
    return v;
  });
}

function main() {
  console.log("viaField", viaField());
  console.log("typedReplacer", typedReplacer());
  console.log("kidRenamed", kidRenamed());
  console.log("tagsCleared", tagsCleared());
  console.log("tagsChanged", tagsChanged());
  console.log("gridChanged", gridChanged());
  console.log("recordDeleted", recordDeleted());
  console.log("grows", grows());
  console.log("anyTop", anyTop());
  console.log("anyKids", anyKids());
}

main();
