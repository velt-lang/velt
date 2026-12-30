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

const target = new Blob(["ab"]);
const labelled = target;
labelled.label = "first";
console.log(labelled.label, target instanceof Blob, target.size);

const quick = new Quick([["a", 1]]);
quick.set("b", 2);
console.log(quick.size, quick.note("b"), quick.get("a"), quick.seen.size);

const last = new File(["abc"], "a.txt");
const other = last;
other.label = "last";
console.log(other.label, last.name, last.size, last instanceof Blob);
