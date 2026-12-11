// Node twin of any_literal_this_proxy.velt.
const target = {
  n: 5,
  twice() {
    return this.n * 2;
  },
  add(k, s) {
    return s + (this.n + k);
  },
};

const traced = new Proxy(target, {
  get(t, k, r) {
    if (k === "twice" || k === "add") {
      console.log("get", k);
    }
    return Reflect.get(t, k, r);
  },
});
console.log(traced.twice());
console.log(traced.add(1, "add:"));

const bare = new Proxy(target, {});
console.log(bare.twice());
console.log(bare.add(2, "bare:"));
console.log(typeof bare.twice);

const viaReflect = Reflect.get(bare, "twice", bare);
console.log(viaReflect.call(bare));
console.log(viaReflect.call(target));
