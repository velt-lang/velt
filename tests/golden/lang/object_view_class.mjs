// Node twin of object_view_class.velt.
let n = 1;

class Base {
  base = 1;
  get doubled() {
    return n * 2;
  }
  get value() {
    return n;
  }
  set value(v) {
    n = v;
  }
}

class Sub extends Base {
  #p = 1;
  own = "o";
           get value() {
    return n + 100 + this.#p;
  }
           set value(v) {
    n = v * 10;
  }
  hello() {
    return "hi";
  }
}

const s = new Sub();
const u = s;
const v = u;
v.value = 2;
console.log(n, v.value);
v.own = "w";
v.base = 7;
console.log(s.own, s.base, v.missing);
console.log(v === (s));
const w = u;
n = 50;
console.log(w.doubled, w.base);
const b = new Sub();
const bv = (b);
bv.value = 3;
bv.base = 9;
console.log(n, b.base);
