// The text of a proxy whose target's class has a `toString()` or `valueOf()` that the class the
// proxy is typed as lacks: the method runs with the proxy as `this`, so its reads go through the
// `get` trap (#5909).
class A {
  n = 1;
}
class B extends A {
  toString() {
    return "B" + this.n;
  }
}
class V extends B {
  valueOf() {
    return 40 + this.n;
  }
}

let reads = 0;
function twice(t) {
  return new Proxy(t , {
    get: (o , k) => {
      if (k === "n") {
        reads++;
        return o[k] * 2;
      }
      return o[k];
    },
  });
}
function bare(t) {
  return new Proxy(t , {});
}
function show(a) {
  console.log(`${a}`, String(a), "" + a, [a].join(), `${[a, a]}`);
}

for (const a of [new A(), new B(), new V()]) {
  show(a);
  show(bare(a));
  show(twice(a));
}
console.log(reads);
const xs = [twice(new B()), new B(), bare(new V()), twice(new A())];
console.log(xs.join("|"));
function maybe(a) {
  return `${a}` + a;
}
console.log(maybe(twice(new V())), maybe(null));
const other = new Proxy({ n: 5 } , {});
console.log(`${other}`, "" + other);
