// check: no leaks
// What a promise rejects with reaches a `catch` as it was thrown, whatever its type, in a program
// that holds a promise that rejects as `any`, where every promise of that value type rejects with
// an `any` (#5937): one or nothing, a literal, a symbol, a tuple, a union.
class Refused extends Error {}

class Worse extends Refused {}

async function orNull(k) {
  await null;
  if (k < 9) {
    throw (k > 0 ? new Refused("one") : null);
  }
  return k;
}

async function orUndefined(k) {
  if (k < 9) {
    throw (k > 0 ? "text" : undefined);
  }
  return k;
}

async function literal(k) {
  if (k < 9) {
    throw (k > 0 ? "a" : "b");
  }
  return k;
}

async function symbol(k) {
  if (k < 9) {
    throw Symbol("s");
  }
  return k;
}

async function tuple(k) {
  if (k < 9) {
    throw [k, "t"];
  }
  return k;
}

async function mixed(k) {
  if (k < 5) {
    throw (k > 0 ? new Worse("w") : 5);
  }
  return k;
}

async function object(k) {
  if (k < 9) {
    throw { code: k };
  }
  return k;
}

async function twice(p) {
  return (await p) * 2;
}

async function main() {
  const held = { v: Promise.reject (new Error("held")) };
  try {
    await (held).v;
  } catch (e) {
    console.log((e).message);
  }
  for (const k of [0, 1, 9]) {
    try {
      console.log("orNull", await orNull(k));
    } catch (e) {
      console.log("orNull", e === null ? "null" : e.message);
    }
    try {
      console.log("orUndefined", await orUndefined(k));
    } catch (e) {
      console.log("orUndefined", e);
    }
    try {
      console.log("literal", await literal(k));
    } catch (e) {
      console.log("literal", e);
    }
    try {
      console.log("symbol", await symbol(k));
    } catch (e) {
      console.log("symbol", e.toString());
    }
    try {
      console.log("tuple", await tuple(k));
    } catch (e) {
      console.log("tuple", e[0], e[1]);
    }
  }
  for (const k of [0, 1, 9]) {
    try {
      console.log("mixed", await mixed(k));
    } catch (e) {
      console.log("mixed", String(e));
    }
    try {
      console.log("twice", await twice(mixed(k)));
    } catch (e) {
      console.log("twice", String(e));
    }
  }
  try {
    await object(3);
  } catch (e) {
    console.log("object", e.code);
  }
  try {
    await Promise.all([literal(9), literal(1)]);
  } catch (e) {
    console.log("all", e);
  }
  console.log(await orNull(0).catch((e) => (e === null ? 1 : 2)));
  console.log(await Promise.all([literal(9), tuple(9)]));
}

main();
