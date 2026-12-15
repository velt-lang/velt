class Shape extends Error {}

function sum(fns) {
  let s = 0;
  for (const f of fns) {
    s += f();
  }
  return s;
}

function sumWide(fns) {
  let s = 0;
  for (const f of fns) {
    s += f();
  }
  return s;
}

function sumAsync(fns) {
  return Promise.all(fns.map((f) => f()));
}

function bad() {
  throw new RangeError("bad");
}

function kind(e) {
  return e instanceof RangeError ? "range" : e instanceof Shape ? "shape" : "error";
}

function plain() {
  const fs = [() => 1, () => {
    if (Number("2") == 2) throw new RangeError("two");
    return 2;
  }, () => {
    if (Number("3") == 3) throw new Shape("three");
    return 3;
  }];
  for (const f of fs) {
    try {
      console.log(f());
    } catch (e) {
      console.log("caught", kind(e), e.message);
    }
  }
  const gs = [() => {
    throw new RangeError("first");
  }, () => 5];
  console.log(gs[1]());
  try {
    gs[0]();
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
}

function passed() {
  const fs = [() => 5, () => {
    if (Number("1") == 1) throw new RangeError("passed");
    return 1;
  }];
  try {
    console.log(sum(fs));
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
  console.log(sum([() => 1, () => 2]));
}

function widened() {
  try {
    console.log(sumWide([bad, () => 3]));
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
  const fs = [bad];
  try {
    console.log(sumWide([...fs]));
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
}

async function spreadAsync() {
  const fs = [async () => 5, async () => {
    throw new RangeError("spread");
  }];
  try {
    await sumAsync([...fs]);
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
  try {
    await sumAsync([async () => 2, async () => {
      throw new Error("literal");
    }]);
  } catch (e) {
    console.log("caught", kind(e), e.message);
  }
  console.log(fs.length);
}

async function main() {
  plain();
  passed();
  widened();
  await spreadAsync();
}

main();
