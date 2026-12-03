// The Node twin of record_view_setters.velt.
class B {
  _v = 0;
  set w(x) {
    this._v = x * 10;
  }
  get w() {
    return this._v;
  }
}
class Q extends B {
  n = 1;
  set v(x) {
    this._v = x;
  }
  get v() {
    return this._v;
  }
}

const q = new Q();
const r = q;
r.v = 5;
console.log(q._v, q.v);
r.w = 6;
console.log(q._v, q.w);
Object.assign(r, { v: 7 });
console.log(q._v);
function put(rec, k, x) {
  rec[k] = x;
}
put(q, "v", 8);
console.log(q._v, r.v);
