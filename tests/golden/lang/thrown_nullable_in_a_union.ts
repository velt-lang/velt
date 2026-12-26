// check: no leaks
// check: also with VELT_THREADS=1
// check: also with VELT_THREADS=8
// A generic function that throws a `V` which may be `undefined` or `null`: what it throws is caught by
// `await`, given to `then`, and settles as any other value.
class Own extends Error {
  code = 3;
}

function made(): (x: number) => number {
  return (x) => x;
}

const k = made();

async function giving<T, V>(
  body: () => Promise<T>,
  v: V,
  own: boolean,
): Promise<T> {
  await null;
  if (own) {
    await body();
  }
  throw v;
}

async function through<T, V>(
  body: () => Promise<T>,
  v: V,
  own: boolean,
): Promise<T> {
  return await giving(body, v, own);
}

function sync<V>(body: () => void, v: V): number {
  body();
  throw v;
}

const text = "s" as (string | undefined);
const none = undefined as (string | undefined);
const empty = null as string | null;
const many = ["a", "b"] as string[] | null;
const failing = async (): Promise<number> => {
  throw new Own("own");
};

// The callback throws nothing, which is known from the start, or once its function value is.
console.log("then", await giving(async () => 1, text, false).then(() => "", (e: any) => `${e}`));
console.log("then", await giving(async () => k(1), text, false).then(() => "", (e: any) => `${e}`));
console.log("then", await giving(async () => k(1), none, true).then(() => "", (e: any) => `${e}`));
console.log("then", await giving(async () => k(1), empty, false).then(() => "", (e: any) => `${e}`));
console.log("catch", await giving(async () => k(1), many, false).catch((e: any) => `${e?.join()}`));
console.log("through", await through(async () => k(1), text, false).then(() => "", (e: any) => `${e}`));
try {
  await giving(async () => k(1), none, false);
} catch (e) {
  console.log("await", e);
}

// The callback throws an error of its own.
for (const v of [text, none]) {
  for (const own of [false, true]) {
    try {
      await giving(failing, v, own);
    } catch (e) {
      console.log("await", e instanceof Own ? e.code : e);
    }
    console.log("then", await through(failing, v, own).then(() => "", (e: any) => `${e}`));
  }
}
const settled = await Promise.allSettled([
  giving(failing, many, true),
  giving(failing, many, false),
  giving(failing, empty, false),
]);
console.log(settled.map((r) => r.status === "rejected" ? `${r.reason}` : "").join(" "));

for (const v of [text, none]) {
  for (const own of [false, true]) {
    try {
      sync(
        () => {
          if (own) {
            throw new Own("sync");
          }
        },
        v,
      );
    } catch (e) {
      console.log("sync", `${e}`);
    }
  }
}
