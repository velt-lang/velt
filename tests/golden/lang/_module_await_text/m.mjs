// The Node twin of tests/golden/lang/_module_await_text/m.velt.
console.log("after await");
const label = `await ${"text"}`;
console.log(label, 'await', "a.await");
// await in a comment
/* await in a block comment */
export const later = async () => {
  await Promise.resolve();
  return 2;
};
export const x = 1;
