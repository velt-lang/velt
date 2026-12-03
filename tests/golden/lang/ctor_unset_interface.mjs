// The Node twin of tests/golden/lang/ctor_unset_interface.velt (the same program without its
// types).
class Sq {
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s * this.s;
  }
}

function probe(a) {
  console.log(a);
  const d = a;
  console.log(typeof d.shape, d.shape === undefined, typeof d.obj, typeof d.fn);
  console.log(JSON.stringify(d), Object.keys(d));
}

class H {
  shape;
  obj;
  fn;
  constructor(n) {
    probe(this);
    this.shape = new Sq(n);
    this.obj = new Sq(n + 1);
    this.fn = () => n;
  }
}

class L {
  shape;
  constructor() {
    const self = this;
    console.log(self);
    this.shape ??= new Sq(5);
    console.log(this.shape.area());
  }
}

const h = new H(2);
console.log(h.shape.area(), h.obj.area());
new L();
