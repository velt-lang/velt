// Node twin of named_fn_through_site_throws.velt: the same program with its types removed.
// A named function used as a callback that calls through a function type written without
// `throws` throws what was stored into that type (#3041).

class A extends Error {
  a = 1;
}

class B extends Error {
  b = 2;
}

const hs = [];

function viaH(e) {
  hs[0](e);
}

async function work(fail) {
  if (fail) throw new B("b");
  return 1;
}

async function main() {
  hs.push((e) => {
    throw new A("a from " + (e instanceof B ? "B" : "other"));
  });
  for (const fail of [false, true]) {
    try {
      const v = await work(fail).catch(viaH);
      console.log("value " + v);
    } catch (e) {
      console.log("caught A " + e.a + ": " + e.message);
    }
  }
}

main();
