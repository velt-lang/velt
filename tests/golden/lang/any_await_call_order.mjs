// The Node twin of tests/golden/lang/any_await_call_order.velt (the same program without its types).
class Box {
  async run(n) {
    console.log("run " + n);
    await null;
    console.log("run later " + n);
    return n;
  }
}
function note(name) {
  Promise.resolve().then(()=>console.log("tick " + name));
}
async function main() {
  const f = async (n)=>{
    console.log("in " + n);
    await null;
    console.log("out " + n);
    return n * 10;
  };
  note("a");
  console.log("got " + await f(1));
  note("b");
  const kept = f(2);
  console.log("kept");
  console.log("got " + await kept);
  note("c");
  f(3);
  console.log("dropped");
  await null;
  const o = new Box();
  note("d");
  console.log("got " + await o.run(4));
  const pass = (p)=>{
    console.log("passed");
    return p;
  };
  note("e");
  console.log("got " + await pass(f(5)));
  const all = await Promise.all([
    6,
    7
  ].map((n)=>{
    const p = f(n);
    console.log("mapped " + n);
    return p;
  }));
  console.log(all.join());
  const none = async ()=>"none";
  const missing = async (a, b)=>`${a} ${b}`;
  console.log(await none(), await missing(1), await missing());
  try {
    const boom = async ()=>{
      console.log("boom");
      throw new Error("b");
    };
    await boom();
  } catch (e) {
    console.log("caught " + String(e));
  }
}
main();
