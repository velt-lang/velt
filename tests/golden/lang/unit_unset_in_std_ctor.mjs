// The Node twin of tests/golden/lang/unit_unset_in_std_ctor.velt; its .out is what Node prints.
class Late extends Map {
  order = new Set();
  set(key, value) {
    this.order.add(key);
    return super.set(key, value);
  }
}

class Quick extends Late {}

const empty = new Quick();
empty.set("a", 1);
console.log(empty.size, empty.order.size);

const file = new File(["abc"], "a.txt");
console.log(file.size, file instanceof File);

const filled = new Quick([["b", 2]]);
console.log("not reached", filled.size);
