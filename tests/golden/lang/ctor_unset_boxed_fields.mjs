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
  constructor() {
    probe(this);
    this.nums = [1, 2];
    this.sqs = [new Sq(3)];
    this.shapes = [new Sq(4)];
    this.pair = [new Sq(5), 6];
    this.ipair = [new Sq(7), 8];
    this.p = Promise.resolve(9);
    this.sym = Symbol("k");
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
const g = new Gen([1]);
console.log(g.item);
