// The Node twin of tests/golden/lang/promise_catch_other_async.velt; its .out is what Node 22 prints.
async function work(fail) {
  if (fail) throw new Error("w");
}

async function main() {
  const bad = Promise.reject(new Error("bad"));
  const good = Promise.resolve(7);
  const a = await bad.catch(async () => "s");
  console.log(typeof a, a);
  const b = await good.catch(async () => "s");
  console.log(typeof b, b);
  const c = await bad.catch(async (e) => {
    await null;
    return (e).message.length > 1;
  });
  console.log(typeof c, c);
  const d = await bad.catch(async () => [1, 2]).then((v) => (typeof v == "number" ? v : v.length));
  console.log(d);
  const w = await work(true).catch(async () => 3);
  bad.catch(async () => "dropped");
  work(true).catch(async () => 1);
  console.log(typeof w, w);
  const r = Promise.reject(new Error("r"));
  const f = await r.catch(async (e) => {
    throw new Error("inner " + (e).message);
  }).catch(async (e) => (e).message.length);
  console.log(f);
}

main();
