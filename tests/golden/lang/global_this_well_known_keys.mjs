class Bag {
  [globalThis.Symbol.iterator]() {
    return [1, 2][Symbol.iterator]();
  }
}

const gen = {
  *[globalThis.Symbol.iterator]() {
    yield 3;
  },
};

const APP = Symbol.for("app.k");

class Registered {
  [globalThis.Symbol.for("app.k")]() {
    return "registered";
  }
}

class Res {
  [globalThis.Symbol.dispose]() {
    console.log("disposed");
  }
}

class Ticks {
  async *[globalThis.Symbol.asyncIterator]() {
    yield 7;
  }
}

function shadowed() {
  const Symbol = "shadow";
  class Letters {
    [globalThis.Symbol.iterator]() {
      return ["x", "y"][globalThis.Symbol.iterator]();
    }
  }
  return Symbol + " " + [...new Letters()].join("");
}

async function main() {
  const it = [5, 6][globalThis.Symbol.iterator]();
  console.log([...new Bag()], [...gen], it.next().value);
  console.log(new Registered()[APP]());
  new Res()[Symbol.dispose]();
  for await (const v of new Ticks()) console.log(v);
  console.log(shadowed());
}

main();
