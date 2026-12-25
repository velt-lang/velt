// check: no leaks
// `throw e` of a `TypeError` of Velt's own checks hands it to the next `catch` of the function,
// past the `finally` blocks between, and an error made of it keeps it (#5742).
class App extends Error {
  code = 7;
}
class Wrapped extends Error {
  why;
  constructor(message, why) {
    super(message);
    this.why = why;
  }
}
const log = [];

function wrap(z) {
  try {
    return "" + z.q;
  } catch (e) {
    throw new Wrapped("wrapped", e);
  }
}
function wrapped(z) {
  try {
    return wrap(z);
  } catch (e) {
    return e instanceof Wrapped ? `${e.message} ${(e.why).message}` : "?";
  }
}

function both(z, k) {
  try {
    const held = "k" + k;
    try {
      if (k === 1) throw new App("app");
      return held + z.q;
    } catch (e) {
      log.push((e).message);
      if (k === 2) return "two";
      throw e;
    } finally {
      log.push("f" + k);
    }
  } catch (e) {
    return e instanceof App ? `App ${e.code}` : (e).name;
  }
}

// Only what the inner `catch` doesn't know goes on.
function tested(z, bad) {
  try {
    try {
      if (bad) throw new App("bad");
      return "" + z.q;
    } catch (e) {
      if (e instanceof App) return "App";
      throw e;
    }
  } catch (e) {
    return "outer " + (e).message;
  }
}

// Of several errors, what no test ruled out.
class Bad extends Error {
  b = 2;
}
function several(z, k) {
  try {
    try {
      if (k === 1) throw new App("a");
      if (k === 2) throw new Bad("b");
      return "" + z.q;
    } catch (e) {
      if (e instanceof Bad) return `Bad ${e.b}`;
      throw e;
    }
  } catch (e) {
    return e instanceof App ? "App!" : e instanceof TypeError ? "TypeError!" : "?";
  }
}

// Thrown again in a `try` of the `catch`.
function inside(z) {
  try {
    return "" + z.q;
  } catch (e) {
    try {
      throw e;
    } catch (f) {
      return "inside " + (f).name;
    }
  }
}

function goesOn(z) {
  let s = "s";
  try {
    try {
      s += z.q;
    } catch (e) {
      s += "1";
      throw e;
    }
    s += "2";
  } catch (e) {
    s += (e).name;
  }
  return s + "3";
}

async function awaited(z) {
  let s = "a";
  try {
    try {
      await null;
      s += z.q;
    } catch (e) {
      await null;
      s += "c";
      throw e;
    }
  } catch (e) {
    await null;
    s += (e).name;
  }
  return s;
}

async function main() {
  console.log(wrapped({ q: 1 }), "|", wrapped(null));
  for (let k = 0; k < 3; k++) console.log(both({ q: k }, k), both(null, k), log.splice(0).join());
  console.log(tested({ q: 1 }, false), tested(null, true), tested(null, false));
  console.log(several({ q: 1 }, 0), several(null, 0), several(null, 1), several(null, 2));
  console.log(inside({ q: 1 }), inside(null));
  console.log(goesOn({ q: 1 }), goesOn(null));
  console.log(await awaited({ q: 1 }), await awaited(null));
}
main();
