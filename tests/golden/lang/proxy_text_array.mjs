// Node twin of proxy_text_array.velt.
let log = "";
const arr = new Proxy([1, 2], {
  get(t, k, r) {
    log += String(k) + " ";
    if (k === "1") {
      return 20;
    }
    return Reflect.get(t, k, r);
  },
});
console.log(String(arr), `${arr}`, arr + "");
console.log(log);
