// A function converted through `unknown` or `any` to a function type it doesn't convert to
// directly (another result type) is called through `any`: what it throws reaches the caller,
// as in JavaScript, also where the function type returns a promise and the function throws
// before returning one (sigx's `refTupleFetcher<T, any>`).
class LookupError extends Error {}




const lookup = (key) => {
  if (key === "one") return 1;
  throw new LookupError(`no ${key}`);
};

const fetchOne = (key, attempt) => {
  if (key === "one") return Promise.resolve(attempt);
  throw new LookupError(`cannot fetch ${key}`);
};

function viaUnknown(key) {
  const f = lookup;
  return f(key);
}

const held = lookup;

async function load(key, given) {
  let fetcher = given;
  fetcher ??= fetchOne;
  return await fetcher(key, 2);
}

async function main() {
  console.log(viaUnknown("one"));
  try {
    viaUnknown("two");
  } catch (e) {
    console.log("caught", e.message, e instanceof LookupError);
  }
  const g = held;
  try {
    g("three");
  } catch (e) {
    console.log("caught", e.message);
  }
  console.log(await load("one"));
  try {
    await load("four");
  } catch (e) {
    console.log("rejected", e.message, e instanceof LookupError);
  }
}

main();
