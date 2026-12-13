// The Node twin of tests/golden/lang/any_not_fn_catch_union.velt (the same program without
// its types).
class Boom extends Error {}

const o= { f: (x) => x + 1 };
const n = Number(process.argv.length) > 100;

function textOf() {
  try {
    if (n) {
      throw new RangeError("r");
    }
    o.missing();
  } catch (e) {
    console.log(`${e}`);
  }
}

function silent() {
  try {
    if (n) {
      throw new Boom("b");
    }
    o.missing();
  } catch (e) {
    console.log("silent caught");
  }
}

function kinds() {
  try {
    if (n) {
      throw new Boom("b");
    }
    o.missing();
  } catch (e) {
    console.log("kinds", e instanceof Boom, e instanceof TypeError);
  }
}

function message() {
  try {
    if (n) {
      throw new RangeError("r");
    }
    o.other(1);
  } catch (e) {
    console.log("message", e.message);
  }
}

function boomFirst() {
  try {
    if (!n) {
      throw new Boom("first");
    }
    o.missing();
  } catch (e) {
    console.log("boom first", e instanceof Boom, `${e}`);
  }
}

function main() {
  textOf();
  silent();
  kinds();
  message();
  boomFirst();
  console.log("end");
}
main();
