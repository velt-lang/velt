// Node twin of object_view_to_string.velt.
// A view of a class instance that converts itself to a string or a number (`toString`,
// `valueOf`) converts as the instance does, though its type has neither (#4795), as in Node.
class A {
  x = 1;
  toString() {
    return "str" + this.x;
  }
  valueOf() {
    return 40 + this.x;
  }
}
const a = new A();
console.log(`${a}`, a + "");
const v = a;
v.x = 2;
console.log(`${v}`);
console.log(String(v), [v].join());
console.log(v + "");
