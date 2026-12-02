// The Node twin of tests/golden/lang/promise_reject_infers_never.velt (the same program without
// its types).
async function settle(q) {
  return q.then((v) => "ok " + v).catch((e) => "bad " + e.message);
}
function id(q) {
  return q;
}
function wrap(q) {
  return q.then((v) => [v]);
}
async function orElse(q, fallback) {
  try {
    return await q;
  } catch (e) {
    console.log("caught", e.message);
    return fallback;
  }
}
function first(xs) {
  return xs[0];
}
async function main() {
  console.log(await settle(Promise.reject(new Error("x"))));
  const p = Promise.reject(new Error("y"));
  console.log(await settle(p));
  try {
    await wrap(Promise.reject(new Error("z")));
  } catch (e) {
    console.log("wrap", e.message);
  }
  console.log(await orElse(Promise.reject(new Error("t")), 7));
  console.log(await orElse(Promise.resolve(3), 7));
  const ids = await Promise.allSettled([id(Promise.reject(new Error("w"))), id(Promise.resolve(1))]);
  console.log(ids.map((r) => r.status));
  const none = [];
  console.log(first(none));
  try {
    await Promise.all([Promise.reject(new Error("all")), Promise.resolve(1)]);
  } catch (e) {
    console.log("all", e.message);
  }
  const s = await Promise.allSettled([
    Promise.reject(new Error("first")),
    Promise.resolve("b"),
    Promise.reject(new Error("third")),
  ]);
  for (const r of s) {
    if (r.status === "fulfilled") {
      console.log("value", r.value);
    } else {
      console.log("reason", r.reason.message);
    }
  }
}
main();
