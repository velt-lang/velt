// Node twin of object_view_element_text.velt.
class A {
  x = 1;
  toString() {
    return "s" + this.x;
  }
}
class B {
  x = 5;
  valueOf() {
    return 10 + this.x;
  }
}
class Tag {
  x = 0;
  get [Symbol.toStringTag]() {
    return "Tag";
  }
}
class Failed extends Error {
  x = 4;
}

const v = new A();
const w = new B();
const t = new Tag();
const e = new Failed("boom");
const n = null;
const plain = { x: 3 };
v.x = 2;
console.log([v, plain].join("|"));
console.log(`${[v, w]}`);
console.log("" + [w, v]);
console.log([plain].join(), String([plain, plain]));
console.log([t, e, v].join(" "), e.x);
console.log(`[${[n, v, n]}]`);
