// See the .velt.
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

const refuses = (i) => {
  if (i > 5) {
    throw new Error(`refused ${i}`);
  }
  return Promise.resolve(`let through ${i}`);
};

async function told(f) {
  try {
    return await f();
  } catch (e) {
    return `caught ${e}`;
  }
}

async function inCallback(around) {
  const go = async (i) => {
    if (i < around.length) {
      return await around[i](() => go(i + 1));
    }
    return `end ${i}`;
  };
  return await go(0);
}

async function declared(names) {
  async function go(i) {
    if (i === names.length) {
      throw new Error("over");
    }
    const next = () => go(i + 1);
    return names[i] + await told(next);
  }
  return await go(0);
}

async function generic(items, shown) {
  const go = async (i) => {
    const next = () => go(i + 1);
    return i < items.length ? shown(items[i]) + ";" + await next(): "";
  };
  return await go(0);
}

async function writes(names) {
  let calls = 0;
  const go = async (i) => {
    calls += 1;
    await sleep(1);
    return i < names.length ? names[i] + await go(i + 1): ` ${calls}`;
  };
  return await go(0);
}

async function eachOther(names) {
  const plain = (i) => {
    const next = () => later(i);
    return next();
  };
  const later = async (i) => {
    const next = () => plain(i + 1);
    return i < names.length ? names[i] + "," + await next(): "end";
  };
  return await plain(0);
}

async function main() {
  console.log(await told(() => refuses(1)), await told(() => refuses(6)));
  const pass = async (go) => await go();
  const twice = async (go) => (await go()) + "+" + await go();
  console.log(await inCallback([]), await inCallback([pass]), await inCallback([pass, twice]));
  const no = () => {
    throw new Error("no");
  };
  console.log(await told(() => inCallback([pass, no])));
  console.log(await declared(["a", "b"]));
  console.log(await generic([1, 2], (x) => `n${x}`), await generic(["x"], (x) => x));
  console.log(await writes(["a", "b"]), await eachOther(["a", "b", "c"]));
}
main();
