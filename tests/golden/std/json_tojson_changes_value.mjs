// A `toJSON` that changes the value being written through another object holding part of it:
// the writer reads each member when it reaches it, as Node does. An array's length is read
// once: an element a `toJSON` takes away is written `null` (it panicked with an index out of
// bounds). A record's keys are those it had when its writing began: one taken away is left
// out, and a value changed is written as it is then. The same through `any`.
class Item {
  name;
  list = [];
  constructor(n) {
    this.name = n;
  }
  toJSON() {
    this.list.length = 0;
    return this.name;
  }
}

class Entry {
  name;
  data;
  constructor(n, data) {
    this.name = n;
    this.data = data;
  }
  toJSON() {
    delete this.data["b"];
    if (this.name === "a") {
      this.data["c"] = new Entry("c2", this.data);
    }
    return this.name;
  }
}

class Renames {
  name;
  other = null;
  constructor(n) {
    this.name = n;
  }
  toJSON() {
    if (this.other != null) {
      this.other.name = "renamed";
    }
    return { name: this.name };
  }
}

function emptied() {
  const list = [];
  for (const n of ["a", "b", "c"]) {
    const it = new Item(n);
    it.list = list;
    list.push(it);
  }
  return JSON.stringify(list);
}

function nested() {
  const list = [];
  for (const n of ["a", "b"]) {
    const it = new Item(n);
    it.list = list;
    list.push(it);
  }
  return JSON.stringify({ items: list, after: "x" });
}

function deleted() {
  const data = {};
  data["a"] = new Entry("a", data);
  data["b"] = new Entry("b", data);
  data["c"] = new Entry("c", data);
  return JSON.stringify(data);
}

function renamed() {
  const a = new Renames("a");
  const b = new Renames("b");
  a.other = b;
  return JSON.stringify([a, b]);
}

function anyEmptied() {
  const list = [];
  for (const n of ["a", "b", "c"]) {
    const it = new Item(n);
    it.list = list;
    list.push(it);
  }
  return JSON.stringify(list);
}

function anyDeleted() {
  const data = {};
  data["a"] = new Entry("a", data);
  data["b"] = new Entry("b", data);
  data["c"] = new Entry("c", data);
  return JSON.stringify(data);
}

function main() {
  console.log("emptied", emptied());
  console.log("nested", nested());
  console.log("deleted", deleted());
  console.log("renamed", renamed());
  console.log("anyEmptied", anyEmptied());
  console.log("anyDeleted", anyDeleted());
}

main();
