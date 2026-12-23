// The Node twin of tests/golden/lang/any_cast_fn_errors.velt (the same program without its types).
const a = (n)=>{
  if (n > 5) throw new Error("e" + n);
  return true;
};
function show(f) {
  try {
    console.log(f(1));
    f(9);
  } catch (e) {
    console.log("caught " + e);
  }
}
function main() {
  const x = a;
  show(x);
  const o = {
    name: "x",
    f: a,
    extra: 1
  };
  show(o.f);
  const l = [
    a
  ];
  show(l[0]);
}
main();
