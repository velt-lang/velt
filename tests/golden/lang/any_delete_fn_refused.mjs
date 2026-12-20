// Node twin of tests/golden/lang/any_delete_fn_refused.velt.
const f = () => 1;
Object.defineProperty(f, "k", { value: 1 });
try {
  delete f.k;
} catch (e) {
  console.log(e instanceof TypeError, e.message.startsWith("Cannot delete property 'k' of "));
}
console.log(delete f.other);
