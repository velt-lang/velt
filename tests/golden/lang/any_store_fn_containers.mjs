// The Node twin of tests/golden/lang/any_store_fn_containers.velt (the same program without its types).
function main() {
  const list = [];
  const f = (n)=>{
    if (n > 5) throw new Error("w" + n);
    return "x" + n;
  };
  const a = list;
  a.push(f);
  a.unshift(f);
  const map = new Map();
  const am = map;
  am.set("a", f);
  const set = new Set();
  const as = set;
  as.add(f);
  console.log(list.length, map.size, set.size, as.has(f));
  for (const g of [
    ...list,
    map.get("a"),
    ...set
  ]){
    try {
      console.log(g(1));
      g(9);
    } catch (e) {
      console.log("caught " + e);
    }
  }
}
main();
