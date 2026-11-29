const o = { f: (x) => x + 1 };

class MyErr extends Error {
  constructor(code) {
    super("my");
    this.code = code;
  }
}

async function helper(n) {
  if (n > 1) throw new MyErr(n);
  return o.f(n);
}

function show(e) {
  console.log("show", e.code);
}

async function main() {
  try {
    console.log(await helper(1));
    console.log(await helper(2));
  } catch (e) {
    console.log("code", e.code);
  }
  try {
    console.log(await helper(3));
  } catch (e) {
    show(e);
  }
}

main();
