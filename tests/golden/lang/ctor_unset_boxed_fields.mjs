// The Node twin of tests/golden/lang/ctor_unset_boxed_fields.velt (the same program without its
// types).
class Sq {
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s;
  }
}

function probe(x) {
  console.log(x);
  console.log(typeof x.nums, typeof x.sqs, typeof x.pair, typeof x.p, typeof x.sym);
  console.log(JSON.stringify(x), Object.keys(x).length);
}

class H {
  nums;
  sqs;
  shapes;
  pair;
  ipair;
  p;
  sym;
  later;
  ilater;
  arrs;
  obj;
  iobj;
  fobj;
  constructor() {
    probe(this);
    this.nums = [1, 2];
    this.sqs = [new Sq(3)];
    this.shapes = [new Sq(4)];
    this.pair = [new Sq(5), 6];
    this.ipair = [new Sq(7), 8];
    this.p = Promise.resolve(9);
    this.sym = Symbol("k");
    this.later = [1, new Sq(2)];
    this.ilater = ["x", new Sq(3)];
    this.arrs = [4, [new Sq(5)]];
    this.obj = { a: new Sq(6) };
    this.iobj = { s: new Sq(7), k: 8 };
    this.fobj = { f: () => 9 };
  }
}

class Gen {
  item;
  constructor(v) {
    probe(this);
    this.item = v;
  }
}

const h = new H();
console.log(h.nums, h.sqs.length, h.shapes[0].area(), h.pair[1], h.ipair[0].area(), typeof h.sym);
console.log(h.later[1].area(), h.ilater[1].area(), h.arrs[1][0].area(), h.obj.a.area(), h.iobj.s.area(), h.fobj.f());
const g = new Gen([1]);
console.log(g.item);
