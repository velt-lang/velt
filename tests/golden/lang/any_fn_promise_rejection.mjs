// A function held as `any` or `unknown` and called as a function type returning a
// `Promise<T>` written without an error type: the promise its call returns rejects with what
// the function's promise rejects with, as in JavaScript, also where the same type holds a
// function that throws before returning its promise (#4871).
class LookupError extends Error {}




const fetchOne = (key, attempt) => {
  if (key === "one") return Promise.resolve(attempt);
  throw new LookupError(`cannot fetch ${key}`);
};

const fetchLater = async (key, attempt) => {
  if (key === "one") return attempt * 10;
  throw new LookupError(`rejected ${key}`);
};

const loadLater = async (key) => {
  if (key === "one") return 1;
  throw new LookupError(`no ${key}`);
};

async function main() {
  const now = fetchOne;
  try {
    await now("x", 1);
  } catch (e) {
    console.log("thrown", e.message);
  }
  const later = fetchLater;
  console.log(await later("one", 3));
  try {
    await later("five", 1);
  } catch (e) {
    console.log("rejected", e.message, e instanceof LookupError);
  }
  const held = loadLater;
  const load = held;
  console.log(await load("one"));
  await load("two").catch((e) => console.log("caught", e.message));
}

main();
