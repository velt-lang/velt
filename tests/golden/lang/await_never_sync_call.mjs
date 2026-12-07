function fail() {
  throw new Error("f");
}

function f(k) {
  fail();
}

class C {
  stop() {
    throw new Error("m");
  }
}

const g = () => {
  throw new Error("g");
};

async function a() {
  const v = await f(1);
  return v;
}

async function b() {
  return await f(2);
}

async function c() {
  await new C().stop();
}

async function d() {
  const s = await g();
  return s;
}

async function e(x) {
  if (x === null) {
    await fail();
  }
  return x;
}

async function main() {
  for (const run of [a, b]) {
    try {
      console.log(await run());
    } catch (err) {
      console.log("caught", (err).message);
    }
  }
  try {
    await c();
  } catch (err) {
    console.log("caught", (err).message);
  }
  try {
    await d();
  } catch (err) {
    console.log("caught", (err).message);
  }
  try {
    await e(null);
  } catch (err) {
    console.log("caught", (err).message);
  }
  const k = async () => await f(3);
  try {
    await k();
  } catch (err) {
    console.log("caught", (err).message);
  }
}

main();
