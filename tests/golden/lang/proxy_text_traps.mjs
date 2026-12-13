// Node twin of proxy_text_traps.velt.
const log = [];
const traced = new Proxy({ a: 1 }, {
  get(t, k, r) {
    log.push(String(k));
    return Reflect.get(t, k, r);
  },
});
console.log(traced + "", `${traced}`, traced == "[object Object]");
console.log(log.join(","));
const changed = new Proxy({ a: 1 }, {
  get(t, k, r) {
    if (k === "toString") {
      return () => "changed";
    }
    return Reflect.get(t, k, r);
  },
});
console.log(changed + "", `${changed}`);
const tagged = new Proxy({ a: 1 }, {
  get(t, k, r) {
    return k === Symbol.toStringTag ? "Tg" : Reflect.get(t, k, r);
  },
});
console.log(tagged + "", String(tagged));
let seen = "";
const arr = new Proxy([1, 2], {
  get(t, k, r) {
    seen += String(k) + " ";
    if (k === "1") {
      return 20;
    }
    return Reflect.get(t, k, r);
  },
});
console.log(String(arr), `${arr}`, arr + "");
console.log(seen);
