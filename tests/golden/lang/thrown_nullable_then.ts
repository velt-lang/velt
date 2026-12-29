// check: no leaks
// check: also with VELT_THREADS=1
// check: also with VELT_THREADS=8
// The handler of a `then` or `catch` gets what a promise rejects with where that may be `undefined` or
// `null` and the callback calls a function value, which throws nothing: written in place, annotated,
// and by name.
function made(): (x: number) => number {
  return (x) => x;
}

const k = made();

async function giving<T, V>(body: () => Promise<T>, v: V): Promise<T> {
  throw v;
}

function named(e: string | undefined): string {
  return `named ${e}`;
}

const text = "s" as (string | undefined);
const none = undefined as (string | undefined);
const list = ["a", "b"] as string[] | null;

console.log(await giving(async () => k(1), text).then(() => "", (e: any) => `then ${e}`));
console.log(await giving(async () => k(1), none).then(() => "", (e: any) => `then ${e}`));
console.log(await giving(async () => k(1), list).then(() => "", (e: any) => `then ${e}`));
console.log(
  await giving(async () => k(1), text).then(() => "", (e: string | undefined) => `written ${e}`),
);
console.log(await giving(async () => k(1), text).then(() => "", named));
console.log(await giving(async () => k(1), none).catch(named));
console.log(await giving(async () => k(1), text).catch((e: any) => `catch ${e}`));
console.log(await giving(async () => k(1), text).then(() => "").catch((e: any) => `later ${e}`));
