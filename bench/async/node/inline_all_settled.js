// 50,000 `await Promise.all([…])` of three calls that each await a settled value.
async function f(n) {
  await Promise.resolve(0);
  return n;
}

async function main() {
  let s = 0;
  for (let i = 0; i < 50000; i++) {
    const r = await Promise.all([f(i), f(i), f(3)]);
    s += r[0] + r[1] + r[2];
  }
  console.log(s);
}

main();
