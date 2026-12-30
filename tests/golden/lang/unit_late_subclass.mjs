// The Node twin of tests/golden/lang/unit_late_subclass.velt; its .out is what Node prints.
class Late extends Map {
  order = new Set();
  note(key) {
    this.order.add(key);
    return this.order.size;
  }
}

class Quick extends Late {
  seen = new Map();
  get(key) {
    this.seen.set(key, 1);
    return super.get(key);
  }
}

// Only a `Blob` is converted here: that the `File` below is seen as `Named` too follows from its base.
function nameOf(b) {
  const seen = b;
  return `${seen.name ?? "none"} ${b.size}`;
}

console.log(nameOf(new Blob(["ab"])));

const held = [new Blob(["cd"])];
console.log(held[0]);

const quick = new Quick([["a", 1]]);
quick.set("b", 2);
console.log(quick.size, quick.note("b"), quick.get("a"), quick.seen.size);

const last = new File(["abc"], "a.txt", { lastModified: 5 });
console.log(nameOf(last));
held.push(last);
console.log(held[1]);

const entries = [];
entries.push(performance.mark("a", { startTime: 5, detail: { k: 1 } }));
console.log(JSON.stringify(entries));
