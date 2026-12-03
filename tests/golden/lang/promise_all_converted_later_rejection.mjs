// The Node twin of promise_all_converted_later_rejection.velt.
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

async function main() {
  try {
    const ps = [c("x", -1, 0), o("y", -2, 3), c("z", -3, 5)];
    await Promise.all(ps);
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    const rs = [o("r1", 1, 0), c("r2", -6, 3)];
    console.log("race", await Promise.race(rs));
  } catch (e) {
    console.log("caught", (e).message);
  }
  try {
    const qs = [c("q1", -1, 0), o("q2", -2, 3), c("q3", -3, 5)];
    await Promise.all(qs);
    console.log(qs.length);
  } catch (e) {
    console.log("caught", (e).message);
  }
  const ts = [o("t1", 1, 0), c("t2", -6, 3)];
  console.log("race", await Promise.race(ts), ts.length);
  const as = [o("a1", -1, 0), c("a2", 7, 2), o("a3", -3, 4)];
  console.log("any", await Promise.any(as), as.length);
  const ss = [o("s1", -1, 1), c("s2", 7, 2)];
  const st = await Promise.allSettled(ss);
  console.log("settled", st.length, ss.length);
  for (let i = 0; i < 8; i++) {
    await Promise.resolve(0);
  }
  console.log("end");
}

main();
