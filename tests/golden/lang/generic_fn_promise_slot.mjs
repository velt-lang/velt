// The Node twin of tests/golden/lang/generic_fn_promise_slot.velt; its .out is what Node 22 prints.
// Functions stored into one generic function type whose `Promise<T>` result is written without
// `throws` share one promise type, rejecting with what any of them rejects with (#4782): an
// async constant, a constant returning another function's promise, one chosen at run time,
// inline arrows, and an array of them. A caller catches each error by its class.
class LimitError extends Error { limit = 3; }
class OtherError extends Error { other = 9; }

async function fetchPath(u) { return new URL(u).pathname; }
const parsed = (x) => fetchPath(String(x));
const limited = async (x) => { if (String(x).length > 3) throw new LimitError("long"); return "short"; };
async function one(step, input) {
  try { console.log(await step(input)); }
  catch (e) {
    if (e instanceof LimitError) console.log("limit", e.limit);
    else if (e instanceof OtherError) console.log("other", e.other);
    else console.log("name", (e).name);
  }
}
function input0() { return "x"; }
async function main() {
  await one(parsed, "zz");
  await one(limited, "abcdef");
  let pick = input0().length > 0 ? parsed : limited;
  await one(pick, "qq");
  await one(async (x) => { throw new OtherError(String(x)); }, "o");
  await one((x) => Promise.resolve("resolved " + String(x)), "r");
  const steps = [limited, parsed, async (x) => "inline " + String(x)];
  for (const s of steps) await one(s, "http://h/abcd");
}
main();
