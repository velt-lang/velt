// The Node twin of tests/golden/lang/nullable_error_then.velt; its .out is what Node 22 prints.
const k = (x) => x;
async function giving(body, v) {
  throw v;
}
const named = (e) => `named ${e}`;
const text = "s";
const none = undefined;
const list = ["a", "b"];

console.log(await giving(async () => k(1), text).then(() => "", (e) => `then ${e}`));
console.log(await giving(async () => k(1), none).then(() => "", (e) => `then ${e}`));
console.log(await giving(async () => k(1), list).then(() => "", (e) => `then ${e}`));
console.log(await giving(async () => k(1), text).then(() => "", (e) => `written ${e}`));
console.log(await giving(async () => k(1), text).then(() => "", named));
console.log(await giving(async () => k(1), none).catch(named));
console.log(await giving(async () => k(1), text).catch((e) => `catch ${e}`));
console.log(await giving(async () => k(1), text).then(() => "").catch((e) => `later ${e}`));
