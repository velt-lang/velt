// A generic interface method's parameters infer what a promise stored into them rejects with,
// as a method of fixed types' do, and its implementations take it: an object literal's
// generic method, whose parameter types come from the interface or are written there, and a
// class's method, generic or not (sigx's `ServerFnScope.run`), its types written directly or
// through an alias, or as `any`.
class UrlError extends Error {}




class ClassScope {
  async run(source, fn) {
    return await fn();
  }
}

class FixedClassScope {
  async run(source, fn) {
    return await fn();
  }
}

async function through(scope, fn) {
  return await scope.run("src", () => fn());
}

async function fixed(scope, fn) {
  return await scope.run("src", () => fn());
}

async function check(name, run) {
  try {
    console.log(name, await run());
  } catch (e) {
    console.log(name, "caught", e.message, e instanceof UrlError);
  }
}

const bad = async () => {
  throw new UrlError("bad url");
};

async function main() {
  const inferred = { run: async (s, f) => await f() };
  const written = {
    run: async (s, f) => await f(),
  };
  await check("inferred", () => through(inferred, () => 1));
  await check("inferred", () => through(inferred, bad));
  await check("written", () => through(written, bad));
  const viaAlias = { run: async (s, f) => await f() };
  const fixedWritten = {
    run: async (s, f) => await f(),
  };
  const untyped = { run: async (s, f) => await f() };
  await check("alias", () => through(viaAlias, bad));
  await check("fixed written", () => fixed(fixedWritten, bad));
  await check("any", () => through(untyped, bad));
  await check("class", () => through(new ClassScope(), bad));
  await check("fixed class", () => fixed(new FixedClassScope(), bad));
  await check("fixed class", () => fixed(new FixedClassScope(), () => 2));
}

main();
