// The Node twin of tests/golden/lang/any_write_fn_async.velt (the same program without its types).
const load = async (n)=>{
  if (n > 5) throw new Error("e" + n);
  return n;
};
function put(h, f) {
  h.load = f;
}
async function main() {
  const h = {};
  put(h, load);
  console.log(await h.load(1));
  try {
    console.log(await h.load(9));
  } catch (e) {
    console.log("caught " + e);
  }
  put(h, async (n)=>n * 2);
  console.log(await h.load(9));
}
main();
