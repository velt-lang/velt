Symbol.dispose ??= Symbol("Symbol.dispose");
Symbol.asyncDispose ??= Symbol("Symbol.asyncDispose");
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
class Sync {
  id = 1;
  [Symbol.dispose]() {
    console.log("sync", this.id);
  }
}
class Async {
  id = 1;
  async [Symbol.asyncDispose]() {
    await sleep(1);
    console.log("async", this.id);
  }
}
class Both {
  id = 1;
  async [Symbol.asyncDispose]() {
    await sleep(1);
    console.log("both", this.id);
  }
  [Symbol.dispose]() {
    console.log("not this one", this.id);
  }
}

async function kept(x, id) {
  try {
    const read = () => x.id;
    x.id = id;
    return read;
  } finally {
    await (x[Symbol.asyncDispose] ?? x[Symbol.dispose]).call(x);
  }
}

async function later() {
  let late = Promise.resolve(0);
  const x = new Sync();
  try {
    late = (async () => {
      await sleep(1);
      return x.id;
    })();
    x.id = 5;
  } finally {
    x[Symbol.dispose]();
  }
  return await late;
}

async function* counted(reads) {
  const x = new Sync();
  try {
    reads.push(() => x.id);
    x.id = 6;
    yield x.id;
    await sleep(1);
    x.id = 7;
    yield x.id;
  } finally {
    x[Symbol.dispose]();
  }
}

console.log((await kept(new Sync(), 2))());
console.log((await kept(new Async(), 3))());
console.log((await kept(new Both(), 4))());
console.log(await later());
const reads = [];
for await (const n of counted(reads)) console.log(n);
for await (const n of counted(reads)) {
  console.log(n);
  break;
}
console.log(reads.map((r) => r()).join());
