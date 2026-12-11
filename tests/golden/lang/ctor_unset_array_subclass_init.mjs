// The Node twin of tests/golden/lang/ctor_unset_array_subclass_init.velt; its .out is what Node 22 prints.
class Base {
  constructor() {
    console.log("base");
    this.show();
  }
  show() {}
}
class Sub extends Base {
  items = [1, 2];
  show() {
    console.log(typeof this.items, this.items === undefined, this.items == null);
    console.log(this.items ?? [9], !this.items, Array.isArray(this.items));
    console.log("length", this.items.length);
  }
}
const s = new Sub();
console.log("not reached", s.items.length);
