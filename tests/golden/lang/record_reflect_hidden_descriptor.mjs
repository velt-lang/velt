// Node twin of record_reflect_hidden_descriptor.velt.
const t = { a: 1 };
Object.defineProperty(t, "hidden", { value: 9, enumerable: false, writable: true, configurable: true });
Object.defineProperty(t, "fixed", { value: 7, enumerable: false, writable: false, configurable: false });
console.log(Object.keys(t).join());
console.log(Object.getOwnPropertyDescriptor(t, "hidden"));
const x = t;
console.log(Reflect.getOwnPropertyDescriptor(x, "hidden"));
console.log(Reflect.getOwnPropertyDescriptor(x, "fixed"));
console.log(Reflect.getOwnPropertyDescriptor(x, "a"));
const p = new Proxy(t, {
  getOwnPropertyDescriptor(target, k) {
    const d = Reflect.getOwnPropertyDescriptor(target, k);
    console.log("trap", k, d === undefined ? "none" : d.enumerable);
    return d;
  },
});
console.log(Object.keys(p).join());
