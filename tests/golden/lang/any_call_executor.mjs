// Node twin of any_call_executor.velt: the same program with its types removed.
function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}

async function main() {
  const v = await new Promise ((res) => res(helper(4)));
  console.log(v);
  try {
    table.check(-1);
  } catch (e) {
    console.log("caught", `${e}`);
  }
}

main();
