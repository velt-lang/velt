// The Node twin of promise_widen_union.velt.
async function num() {
  return 1;
}
async function nul() {
  return null;
}
async function bad() {
  throw new Error("boom");
}
async function maybe() {
  return null;
}
function take(p) {
  return p;
}
function wide() {
  return num();
}

async function main() {
  console.log(await take(num()), await wide());
  const m = maybe();
  console.log(await m);
  const p = num();
  const q = p;
  console.log(q === p, await q);
  try {
    const r = bad();
    await r;
  } catch (e) {
    console.log("caught", e.message);
  }
  const ps = [num(), Promise.resolve("s")];
  console.log((await Promise.all(ps)).join(","));
  const u = await Promise.all([num(), num()]);
  console.log(u.join(","), u.length);
  const w = await Promise.race([maybe(), Promise.resolve("r")]);
  console.log(w);
  const t = p.then((v) => v);
  console.log(await t);
  try {
    await bad();
  } catch (e) {
    console.log("cast caught", e.message);
  }
  console.log(await num(), await nul());
}
main();
