// The Node twin of tests/golden/lang/async_never_arrow_race.velt; its .out is what Node 22 prints.
const stopA = async (s) => {
  throw new Error(s);
};
async function len(s) {
  return s.length;
}

async function main() {
  try {
    const n = await Promise.race([len("ab"), stopA("race")]);
    console.log("race", n);
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    console.log("race", await Promise.race([stopA("first"), len("abc")]));
  } catch (e) {
    console.log("caught", e.message);
  }
}

await main();
