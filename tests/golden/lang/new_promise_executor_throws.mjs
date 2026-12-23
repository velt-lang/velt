// The Node twin of tests/golden/lang/new_promise_executor_throws.velt (the same program without its types).
class TooLow extends Error {
  code = 3;
}
function check(n) {
  if (n < 0) throw new TooLow("low " + n);
  return n;
}
function text(e) {
  return e instanceof TooLow ? "TooLow " + e.message + " " + e.code : String(e);
}
const make = (n)=>new Promise((resolve)=>{
    resolve(check(n));
  });
function run(f) {
  return new Promise((resolve, reject)=>{
    if (f() > 5) reject(new RangeError("high"));
    resolve(1);
  });
}
class Job {
  last = null;
  start(n) {
    this.last = new Promise((resolve)=>resolve(check(n)));
  }
}
async function main() {
  try {
    await new Promise((resolve)=>{
      throw new RangeError("own");
    });
  } catch (e) {
    console.log("throw:", text(e));
  }
  try {
    console.log(await new Promise((resolve)=>resolve(check(2))));
    console.log(await new Promise((resolve)=>resolve(check(-2))));
  } catch (e) {
    console.log("call:", text(e));
  }
  try {
    await new Promise((resolve)=>{
      check(-3);
      resolve(1);
    });
  } catch (e) {
    console.log("untyped:", text(e));
  }
  try {
    await new Promise((resolve)=>{
      check(-4);
      resolve();
    });
  } catch (e) {
    console.log("void:", text(e));
  }
  for (const n of [
    1,
    -5
  ]){
    try {
      console.log("returned", await make(n));
    } catch (e) {
      console.log("returned:", text(e));
    }
  }
  for (const n of [
    2,
    7,
    -6
  ]){
    try {
      console.log("both", await run(()=>check(n)));
    } catch (e) {
      console.log("both:", text(e));
    }
  }
  const job = new Job();
  job.start(-7);
  try {
    await job.last;
  } catch (e) {
    console.log("field:", text(e));
  }
  const late = await new Promise((resolve)=>{
    resolve(4);
    check(-8);
  });
  console.log("resolved first:", late);
  try {
    await new Promise((resolve, reject)=>{
      reject(new RangeError("rejected"));
      check(-9);
    });
  } catch (e) {
    console.log("rejected first:", text(e));
  }
  const kept = await new Promise((resolve)=>resolve(check(-10))).catch((e)=>{
    console.log("catch:", text(e));
    return 0;
  });
  console.log(kept);
  const outer = await new Promise((resolve)=>{
    new Promise((inner)=>inner(check(-11))).catch((e)=>{
      resolve("nested: " + text(e));
      return 0;
    });
  });
  console.log(outer);
}
main();
