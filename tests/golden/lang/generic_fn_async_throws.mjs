// The Node twin of tests/golden/lang/generic_fn_async_throws.velt; its .out is what Node 22 prints.
// A function stored into a generic function type whose result is a `Promise<T>` written without
// `throws` rejects with what it throws, as one stored into a function type does (#4782): an
// async function, and one returning another's promise (`(a) => fetchPath(a)`, sigx's
// `createFetchHandler`), as constants of a type whose rest parameter the type arguments decide,
// and a generic function type taken as a parameter. Functions that reject with different errors
// share the type's one promise type, so a caller awaiting any of them catches the error, of its
// class.
class CodeError extends Error {
  code = 7;
}
class LimitError extends Error {
  limit = 3;
}

async function fetchPath(u) {
  return new URL(u).pathname;
}

const quiet = async (x) => "quiet " + String(x);
const limited = async (x) => {
  if (String(x).length > 3) throw new LimitError("too long");
  return "short " + String(x);
};
const parsed = (x) => fetchPath(String(x));

async function run(g) {
  return (await g(1)) + (await g("s"));
}

async function main() {
  const h = async (a, ...rest) => {
    if (String(a) === "bad") throw new CodeError("bad input");
    return new URL("http://host/" + String(a)).pathname + rest.length;
  };
  console.log(await h("fine"), await h(3, 4));
  try {
    await h("bad");
  } catch (e) {
    console.log(e instanceof CodeError ? (e).code : "other");
  }
  const fetcher = (a, ...rest) => fetchPath(String(a));
  console.log(await fetcher("http://host/f"));
  try {
    await fetcher("no url");
  } catch (e) {
    console.log("fetcher", (e).name);
  }
  console.log(await run(async (x) => String(x)));
  try {
    await run(async (x) => new URL(String(x)).href);
  } catch (e) {
    console.log("caught", (e).name);
  }
  const steps = [quiet, limited, parsed];
  for (const step of steps) {
    for (const input of ["ab", "abcdef", "http://h/p"]) {
      try {
        console.log(await step(input));
      } catch (e) {
        if (e instanceof LimitError) console.log("limit", e.limit);
        else console.log("other", (e).name);
      }
    }
  }
}
main();
