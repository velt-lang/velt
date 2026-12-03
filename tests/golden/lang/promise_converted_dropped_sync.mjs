// The Node twin of promise_converted_dropped_report.velt.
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

class Third extends Error {}

function keep(w) {
  return 1;
}

function widen(w) {
  return keep(w);
}

async function main() {
  console.log(widen(o("b", -1, 0)));
  console.log("sync");
  for (let i = 0; i < 8; i++) {
    await Promise.resolve(0);
  }
  console.log("end");
}

main();
