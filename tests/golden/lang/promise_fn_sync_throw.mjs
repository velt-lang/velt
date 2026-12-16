// A function returning a promise without being `async` may throw before it returns one, and a
// call of it throws that, as in JavaScript. Stored into a function type returning a promise and
// written without `throws`, its calls throw what it throws then (sigx's default fetcher, which
// throws for a key it can't fetch), and its promise rejects with what that rejects with.
class KeyError extends Error {}
class FetchError extends Error {}



const strict = (key) => {
  if (key.length === 0) throw new KeyError("empty key");
  return Promise.resolve(key.length);
};

const failing = async (key) => {
  throw new FetchError(`cannot fetch ${key}`);
};

function start(fetcher, key) {
  try {
    return fetcher(key);
  } catch (e) {
    console.log("thrown by the call:", e.message);
    return Promise.resolve(-1);
  }
}

async function load(key, given) {
  let fetcher = given;
  fetcher ??= strict;
  return await fetcher(key);
}

async function main() {
  console.log(await start(strict, "abc"));
  console.log(await start(strict, ""));
  try {
    await start(failing, "x");
  } catch (e) {
    console.log("rejected:", e.message);
  }
  console.log(await load("abcd"));
  try {
    await load("");
  } catch (e) {
    console.log("load rejected:", e.message, e instanceof KeyError);
  }
}

main();
