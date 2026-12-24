// A refused `delete` through `any` in a program that defines no properties is a runtime fault, as
// a proxy's own `TypeError`s are (#3917): a `catch` of the same function takes it, and so does a
// caller's (#5594).
// A program that defines properties throws it as any error: lang/any_delete_defined_caller_catch.
function local(o) {
  try {
    delete o.length;
    return "deleted";
  } catch (e) {
    return `local ${(e).message}`;
  }
}
function del(o) {
  delete o.length;
}
console.log(local([1, 2]));
try {
  del([1]);
  console.log("not reached");
} catch (e) {
  console.log("caller", (e).message);
}
