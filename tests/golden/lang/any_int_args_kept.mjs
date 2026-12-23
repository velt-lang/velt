// Node twin of any_int_args_kept.velt.
class P {
  constructor(v) {
    this.v = v;
  }
}

class Q {
  constructor(v) {
    this.v = v;
  }
}

class R {
  constructor(v) {
    this.v = v;
  }
}

class S {
  constructor(...vs) {
    this.vs = vs;
  }
}

const xs = [1];
const a = xs;
a.push(2, 3);
a.unshift(0);
a.splice(1, 1, 7, 8);
console.log(xs.join(","));

const bs = [];
const b = bs;
b.push(255, 0);
console.log(bs.join(","));

const fs = [1];
const f = fs;
f.push(2.5);
f.unshift(-0.5);
f.splice(0, 0, 1e300);
console.log(fs.join(","));

const K = P;
console.log(new K(3).v);
console.log(new K(-2147483648).v);
const L = Q;
console.log(new L(3.5).v);
const M = R;
console.log(new M(200).v);
console.log(new M(null).v);
const N = S;
console.log(new N(1, 2, 3).vs.join(","));
const args = [4, 5];
console.log(new N(...args).vs.join(","));
console.log(new K(...args).v);

// `-0` is 0, as for any argument.
a.push(-0);
console.log(`${xs[xs.length - 1]} ${new K(-0).v}`);

// A default's own cast still cuts.
class D {
  constructor(v, w = Math.trunc(4.9)) {
    this.v = v + w;
  }
}
const E = D;
console.log(new E(1).v, new E(1, 2).v);
