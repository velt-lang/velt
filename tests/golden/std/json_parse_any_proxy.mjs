// Node twin of json_parse_any_proxy.velt.
function wrap(o) {
  return new Proxy(o, {
    get(t, k, r) {
      console.log("get", String(k));
      return Reflect.get(t, k, r);
    }
  });
}
const s = wrap(JSON.parse('{"a":1,"b":2}'));
console.log(s.a);
