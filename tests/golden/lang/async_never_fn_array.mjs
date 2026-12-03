// The Node twin of tests/golden/lang/async_never_fn_array.velt; its .out is what Node 22 prints.
async function note(s) { console.log("note " + s); }
async function stop(s) { console.log("stop " + s); process.exit(5); }
function noteP(s) { console.log("noteP " + s); return Promise.resolve(); }

async function main() {
  [note, stop];
  [noteP, stop];
  [async (s) => { console.log("arrow " + s); }, stop];
  [stop, note];
  const fs = [note, stop];
  await fs[0]("a");
  const gs = [stop, noteP];
  await gs[1]("b");
  const hs = [async (s) => { console.log("arrow " + s); }, stop];
  await hs[0]("c");
  console.log(fs.length, gs.length, hs.length);
  await fs[1]("end");
  console.log("not reached");
}

main();
