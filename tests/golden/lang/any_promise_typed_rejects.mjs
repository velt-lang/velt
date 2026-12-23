// The Node twin of tests/golden/lang/any_promise_typed_rejects.velt (the same program without its types).
const api = {
  load: async (n)=>{
    if (n > 5) throw new RangeError("load " + n);
    return n;
  }
};
async function call(f, n) {
  return await f(n);
}
async function twice(p) {
  return await p * 2;
}
function load(n) {
  return api.load(n);
}
class Holder {
  p = null;
}
async function show(name, f) {
  try {
    console.log(name, await f());
  } catch (e) {
    console.log(name, String(e));
  }
}
async function main() {
  for (const n of [
    1,
    9
  ]){
    await show("closure", ()=>call((k)=>api.load(k), n));
    await show("variable", async ()=>{
      const p = api.load(n);
      return await p;
    });
    await show("argument", ()=>twice(api.load(n)));
    await show("return", ()=>load(n));
    await show("field", async ()=>{
      const h = new Holder();
      h.p = api.load(n);
      return await h.p;
    });
    await show("array", async ()=>{
      const all = [
        api.load(n)
      ];
      all.push(api.load(1));
      return await all[1] + await all[0];
    });
    const local = async (p)=>await p + 1;
    await show("arrow's argument", ()=>local(api.load(n)));
    const through = async (f)=>await f(n);
    await show("arrow's closure", ()=>through((k)=>api.load(k)));
  }
}
main();
