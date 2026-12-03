// The Node twin of tests/golden/lang/async_never_arrow_join.velt; its .out is what Node 22 prints.
const stopI = async (s) => {
  throw new Error(s);
};
const stopF = async function (s) {
  throw new Error(s);
};
async function grow(s) {
  return s + "!";
}

async function first() {
  const xs = [stopI, grow];
  const ys = [grow, stopF];
  const g = stopI;
  const all = await Promise.all(["a", "b"].map((x) => (x == "z" ? stopI(x) : grow(x))));
  console.log(xs.length, ys.length, all);
  for (const f of [xs[0], xs[1], ys[0], ys[1]]) {
    try {
      console.log(await f("v"));
    } catch (e) {
      console.log("caught", (e).message);
    }
  }
  try {
    await g("q");
  } catch (e) {
    console.log((e).message);
  }
}

const throwsOne = async (s) => {
  if (s == "z") throw new Error(s);
  return s + "?";
};

async function second() {
  const xs = [throwsOne, grow];
  const ys = [grow, throwsOne];
  const ok = Number("1") == 1;
  const t = ok ? throwsOne : grow;
  const all = await Promise.all(["a", "b"].map((x) => (x == "z" ? throwsOne(x) : grow(x))));
  console.log(xs.length, ys.length, await t("t"), all);
}

async function main() {
  await first();
  await second();
}

main();
