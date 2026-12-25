// check: no leaks
// A cast to a type with a promise of a type parameter in it, beside a promise that rejects held as
// `any`: it gives the object itself, and the promise rejects as it does (#5937).
                                            

async function bad() {
  throw new Error("no");
}

async function good (v) {
  await null;
  return v;
}

function open (x) {
  return x;
}

async function get (x) {
  const b = x;
  b.n++;
  return await b.p;
}

async function all (xs) {
  const out = [];
  for (const x of xs) {
    out.push(await x);
  }
  return out;
}

async function main() {
  const r = { p: bad(), n: 1 };
  try {
    await open (r).p;
  } catch (e) {
    console.log("open", (e).message);
  }
  const g = { p: good("s"), n: 1 };
  const o = open (g);
  o.n = 7;
  console.log(g.n, await o.p);
  console.log(await get (g), g.n);
  const h = { p: good(5), n: 1 };
  console.log(await get (h), h.n);
  try {
    await get ({ p: bad(), n: 1 });
  } catch (e) {
    console.log("get", (e).message);
  }
  console.log(await all ([good(1), good(2)]));
  try {
    await all ([bad()]);
  } catch (e) {
    console.log("all", (e).message);
  }
}

main();
