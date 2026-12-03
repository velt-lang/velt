// The Node twin of promise_converted_shared_stored_report.velt.
class Failed extends Error {}
class Other extends Error {}

async function c(name, x, hops) {
  for (let i = 0; i < hops; i++) {
    await Promise.resolve(0);
  }
  if (x < 0) {
    throw new Failed(name);
  }
  return x;
}

async function o(name, x, hops) {
  for (let i = 0; i < hops; i++) {
    await Promise.resolve(0);
  }
  if (x < 0) {
    throw new Other(name);
  }
  return x;
}

function keep(w) {
  return 1;
}

async function main() {
  const qs = [o("b", -1, 2)];
  const n = keep(qs[0]);
  console.log(n, qs.length);
  for (let i = 0; i < 4; i++) {
    await Promise.resolve(0);
  }
  console.log("end");
}

main();
