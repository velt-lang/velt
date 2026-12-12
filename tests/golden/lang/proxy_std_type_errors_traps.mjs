// The Node twin of tests/golden/lang/proxy_std_type_errors_traps.velt (the same program
// without its types).
class TrapError extends Error {}

function make() {
  return new Proxy({ n: 1, m: 2 }, {
    deleteProperty(t, k) {
      if (k === "m") {
        throw new TrapError("no m");
      }
      return false;
    },
  });
}

function passOn(p) {
  delete p.m;
}

function both(p, flag) {
  try {
    if (flag) {
      throw new TypeError("mine");
    }
    delete p.n;
  } catch (e) {
    console.log("both caught", e instanceof TypeError, `${e}`);
  }
  try {
    if (flag) {
      throw new TypeError("mine");
    }
    delete p.m;
  } catch (e) {
    console.log("both trap caught", e instanceof TrapError, `${e}`);
  }
}

function main() {
  const p = make();
  try {
    passOn(p);
  } catch (e) {
    console.log("caller caught trap", e instanceof TrapError);
  }
  try {
    delete p.m;
  } catch (e) {
    console.log("own caught trap", e instanceof TrapError);
  }
  both(p, false);
  console.log("end");
}
main();
