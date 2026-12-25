// The Node twin of tests/golden/lang/wasm_large_async.velt (the same program without its types).
async function add(a, b = 2) {
  await null;
  return a + b;
}
const f = add;
const limited = new Proxy(add, {
  apply (t, self, args) {
    if (args.length > 2) throw new Error("args " + args.length);
    return t(...args);
  }
});
const counter = {
  n: 5,
  async own (a) {
    return this.n + a;
  }
};
async function large(rounds) {
  const out = [];
  for(let i = 0; i < rounds; i++){
    out.push(`0: ${await f(i)} ${await f(i, 0)} ${await limited(i, 0)} ${await counter.own(i)}`);
    out.push(`1: ${await f(i)} ${await f(i, 1)} ${await limited(i, 1)} ${await counter.own(i)}`);
    out.push(`2: ${await f(i)} ${await f(i, 2)} ${await limited(i, 2)} ${await counter.own(i)}`);
    out.push(`3: ${await f(i)} ${await f(i, 3)} ${await limited(i, 3)} ${await counter.own(i)}`);
    out.push(`4: ${await f(i)} ${await f(i, 4)} ${await limited(i, 4)} ${await counter.own(i)}`);
    out.push(`5: ${await f(i)} ${await f(i, 5)} ${await limited(i, 5)} ${await counter.own(i)}`);
    out.push(`6: ${await f(i)} ${await f(i, 6)} ${await limited(i, 6)} ${await counter.own(i)}`);
  }
  try {
    out.push(await limited(1, 2, 3));
  } catch (e) {
    out.push(String(e));
  }
  return out.join("\n");
}
async function main() {
  console.log(await large(2));
}
main();
