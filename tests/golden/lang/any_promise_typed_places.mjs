// The Node twin of tests/golden/lang/any_promise_typed_places.velt (the same program without its types).
const api = {
  load: async (n)=>{
    if (n > 5) throw new RangeError("load " + n);
    return n;
  }
};
class Remote {
  get(n) {
    return api.load(n);
  }
}
class Local {
  async get(n) {
    if (n > 5) throw new TypeError("local " + n);
    return n;
  }
}
function or(p, n) {
  return p ?? api.load(n);
}
function reply(n) {
  return {
    body: api.load(n),
    status: 200
  };
}
class Client {
  load = (n)=>api.load(n);
  first = api.load(9);
}
async function show(name, f) {
  try {
    console.log(name, await f());
  } catch (e) {
    console.log(name, String(e));
  }
}
async function main() {
  const sources = [
    new Remote(),
    new Local()
  ];
  const client = new Client();
  const loads = [
    (n)=>api.load(n)
  ];
  const kept = {};
  await show("initializer", ()=>client.first);
  for (const n of [
    1,
    9
  ]){
    for (const s of sources){
      await show("interface", ()=>s.get(n));
    }
    await show("??", ()=>or(undefined, n));
    await show("object", ()=>reply(n).body);
    await show("field's closure", ()=>client.load(n));
    await show("array's closure", ()=>loads[0](n));
    await show("??=", ()=>{
      kept["k" + n] ??= api.load(n);
      return kept["k" + n];
    });
    await show("all", async ()=>{
      const all = await Promise.all([
        api.load(1),
        api.load(n)
      ]);
      return all[0] + all[1];
    });
  }
}
main();
