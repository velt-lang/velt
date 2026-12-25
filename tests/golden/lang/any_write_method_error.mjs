// The Node twin of tests/golden/lang/any_write_method_error.velt (the same program without its types).
class Store {
  get(n) {
    if (n > 5) throw new Error("get " + n);
    return "ok " + n;
  }
}
function main() {
  const store = new Store();
  const s = store;
  const h = {
    read: (n)=>""
  };
  const a = h;
  a.read = (n)=>s.get(n);
  for (const n of [
    1,
    9
  ]){
    try {
      console.log(h.read(n));
    } catch (e) {
      console.log("caught " + String(e));
    }
  }
}
main();
