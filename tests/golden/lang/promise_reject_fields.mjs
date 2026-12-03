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

async function o(x) {
  return [await say(x.a), await say(x.b)].join(" | ");
}

async function o6(x) {
  return await say(x.p);
}

async function o7(x) {
  return await say(x.p);
}

async function os(xs) {
  const out = [];
  for (const x of xs) out.push(await say(x.p));
  return out.join(" | ");
}

async function osOnce(xs) {
  const out = [];
  for (const x of xs) out.push(await say(x.p));
  return out.join(" | ");
}

async function once() {
  console.log("once pair", await o({ a: Promise.resolve(1), b: Promise.reject(new Error("o1")) }));
  console.log("once one", await o6({ p: Promise.reject(new Error("o6")) }));
  console.log("once object type", await o7({ p: Promise.reject(new Error("o7")) }));
  console.log("once array", await osOnce([{ p: Promise.reject(new Error("o8")) }, { p: Promise.resolve(2) }]));
}

async function every() {
  console.log("pair a", await o({ a: Promise.reject(new Error("pa")), b: Promise.resolve("s") }));
  console.log("pair b", await o({ a: Promise.resolve(1), b: bad("pb") }));
  console.log("pair both", await o({ a: Promise.reject(new Error("x")), b: Promise.reject(new Error("y")) }));
  console.log("one call", await o6({ p: bad("oc") }));
  console.log("object type call", await o7({ p: bad("tc") }));
  console.log("array 0", await os([{ p: bad("s0") }, { p: Promise.resolve(2) }]));
  console.log("array 1", await os([{ p: Promise.resolve(1) }, { p: Promise.reject(new Error("s1")) }]));
  console.log("array 2", await os([{ p: Promise.resolve(1) }, { p: Promise.resolve(2) }, { p: Promise.reject(new Error("s2")) }]));
}

async function main() {
  await once();
  await every();
}

main();
