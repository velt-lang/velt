// Node twin of any_call_deep_result.velt.
class Holder {
  deep() {
    return [[[[[[[[[[[[[[[[[7]]]]]]]]]]]]]]]]];
  }
}

class Pair {
  constructor(value) {
    this.value = value;
  }
  same() {
    return new Pair(this.value);
  }
}

const h = new Holder();
let v = h.deep();
let n = 0;
while (Array.isArray(v)) {
  v = v[0];
  n++;
}
console.log(17, n, v);
const p = new Pair([[[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]]]);
console.log(JSON.stringify(p.same().same().value).length);
