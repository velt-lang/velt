// The Node twin of tests/golden/lang/any_write_fn_async_void.velt (the same program without its types).
class Emitter {
  handlers = [];
  on(f) {
    this.handlers.push(f);
  }
  emit(n) {
    for (const h of this.handlers)h(n);
  }
}
async function main() {
  const h = {
    run: ()=>{}
  };
  const a = h;
  a.run = async ()=>{
    console.log("run");
    await null;
    console.log("run later");
  };
  h.run();
  const e = new Emitter();
  const ae = e;
  ae.on(async (n)=>{
    console.log("on " + n);
    await null;
    console.log("on later " + n);
    return n;
  });
  e.emit(3);
  const f = async (n)=>{
    console.log("called " + n);
    await null;
    console.log("later " + n);
  };
  f("statement");
  const cast = f;
  cast("cast");
  const kept = f("kept");
  console.log("end");
  await kept;
  console.log("awaited");
}
main();
