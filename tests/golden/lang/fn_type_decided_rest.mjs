// The Node twin of tests/golden/lang/fn_type_decided_rest.velt; its .out is what Node 22 prints.
// A function type whose rest parameter its type arguments decide (`...platform: undefined
// extends P ? [platform?: P] : [platform: P]`, sigx's `FetchHandler`), or whose rest tuple has
// optional elements (`...rest: [b?: number, c?: string]`): a call passes the arguments it
// writes, a function of the type sees them as JavaScript does (`rest.length`), and every
// spelling of the type at the same arguments is one type (#379, #938).

function scope (request, f) {
  return f();
}

function createHandler (options) {
  return (request, ...rest) =>
    scope(request, async function handle() {
      const p = rest.length > 0 ? (rest[0]) : (undefined);
      return `${rest.length}:` + (await options.app(request, p));
    });
}

const later = (a, ...rest) => {
  let out = `${a}/${rest.length}`;
  for (const r of rest) out += ` ${r}`;
  return out;
};

function local() {
  const f = (a, ...rest) => a + rest.length;
  return f("x") + " " + f("y", 1) + " " + f("z", 1, "c");
}

async function main() {
  const open = createHandler ({ app: async (u, p) => `${u}:${p}` });
  console.log(await open("/x"), await open("/x2", 5));
  const bound = createHandler ({ app: async (u, p) => `${u}:${p.env}` });
  console.log(await bound("/y", { env: 3 }));
  const same = open;
  console.log(await same("/z"));
  console.log(later("a"), later("b", 2), later("c", 2, "d"));
  console.log(local());
}
main();
