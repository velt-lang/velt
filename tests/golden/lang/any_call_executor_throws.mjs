// The Node twin of tests/golden/lang/any_call_executor_throws.velt (the same program without its types).
function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = {
  check,
  show: ()=>"shown"
};
function helper(x) {
  return table.check(x);
}
async function main() {
  try {
    const v = await new Promise((res)=>res(helper(-4)));
    console.log(v);
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    await new Promise((res, rej)=>{
      table.check(-5);
      res(1);
    });
  } catch (e) {
    console.log("direct", e.message);
  }
  const run = (f)=>new Promise((res)=>res(f()));
  try {
    console.log(await run(()=>table.check(6)));
    console.log(await run(()=>table.check(-6)));
  } catch (e) {
    console.log("given", e.message);
  }
}
main();
