// Node twin of any_text_proxy.velt.
const p = new Proxy({ a: 1 }, {
  ownKeys(t) {
    console.log("ownKeys");
    return Reflect.ownKeys(t);
  },
});
console.log("before");
console.log(String(p));
