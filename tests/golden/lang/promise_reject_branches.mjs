class E1 extends Error {}
class E2 extends Error {}

async function say(p) {
  try {
    return "ok " + String(await p);
  } catch (e) {
    return "rej " + e.message;
  }
}

async function bad(m) {
  throw new Error(m);
}

async function f1() {
  throw new E1("e1");
}

async function f2() {
  throw new E2("e2");
}

async function arr(xs) {
  const out = [];
  for (const p of xs) out.push(await say(p));
  return out.join(" | ");
}

async function arrE(xs) {
  const out = [];
  for (const p of xs) out.push(await say(p));
  return out.join(" | ");
}

async function tup(t) {
  return [await say(t[0]), await say(t[1])].join(" | ");
}

async function once(c) {
  const v = c ? [Promise.resolve(1)] : [Promise.reject(new Error("u1"))];
  console.log("once stored", await arr(v));
  console.log("once passed", await arr(c ? [Promise.resolve(1)] : [bad("u2")]));
  console.log("once tuple", await tup(c ? [Promise.resolve(1), Promise.resolve("s")] : [Promise.resolve(2), Promise.reject(new Error("u5"))]));
}

async function every(c) {
  console.log("first branch rejects", await arr(c ? [Promise.reject(new Error("u8"))] : [Promise.resolve(2)]));
  console.log("second branch rejects", await arr(c ? [Promise.resolve(1)] : [Promise.reject(new Error("u9"))]));
  console.log("both call", await arrE(c ? [f1()] : [f2()]));
  const w = c ? [[Promise.resolve(1)]] : [[Promise.reject(new Error("u4"))]];
  console.log("nested", await arr(w[0]));
  const n = c ? [[Promise.reject(new Error("u6"))]] : [[Promise.resolve(1)]];
  console.log("nested first", await arr(n[0]));
  console.log("tuple 0", await tup(c ? [Promise.reject(new Error("t0")), Promise.resolve("s")] : [Promise.resolve(2), Promise.resolve("t")]));
  console.log("tuple 1", await tup(c ? [Promise.resolve(1), Promise.resolve(5)] : [Promise.resolve(2), bad("t1")]));
  console.log("elements", await arr([c ? Promise.resolve(1) : bad("x"), Promise.resolve(3)]));
}

async function main() {
  await once(true);
  await once(false);
  await every(true);
  await every(false);
}

main();
