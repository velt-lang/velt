// The Node twin of tests/golden/lang/any_call_optional_fn.velt (the same program without its types).
function boom(n) {
  if (n > 5) throw new Error("e" + n);
  return true;
}
function main() {
  const c = {
    f: (n)=>n > 0,
    g: null
  };
  const a = c;
  console.log(a.f(1));
  try {
    a.g(1);
  } catch (e) {
    console.log("null: " + e);
  }
  try {
    a.z(1);
  } catch (e) {
    console.log("left out: " + e);
  }
  a.g = boom;
  a.h = boom;
  for (const n of [
    1,
    9
  ]){
    try {
      console.log(a.g(n));
    } catch (e) {
      console.log("g: " + e);
    }
    try {
      console.log(a.h(n));
    } catch (e) {
      console.log("h: " + e);
    }
  }
  a.h = "s";
  try {
    a.h(1);
  } catch (e) {
    console.log("text: " + e);
  }
  const tag = "t" + a.h;
  a.f = (n)=>{
    a.f = undefined;
    return tag.length > n;
  };
  console.log(a.f(1), a.f === undefined);
}
main();
