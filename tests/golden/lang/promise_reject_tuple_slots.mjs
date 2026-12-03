// The Node twin of tests/golden/lang/promise_reject_tuple_slots.velt (the same program without
// its types).
function pairOf(t) { return t[1]; }
function firstOf(t) { return t[0]; }
function nest(t) { return t[1][0]; }
function rowsOf(rows) { return rows[0][1]; }
async function f1() {
  throw new Error("f1");
}

async function main() {
  console.log(await pairOf([Promise.resolve(1), Promise.reject(new Error("c"))]).catch(() => "caught"));
  console.log(await pairOf([Promise.resolve("s"), f1()]).catch(() => 7));
  console.log(await firstOf([Promise.reject(new Error("a")), Promise.resolve(2)]).catch(() => "first"));
  console.log(await nest([[Promise.resolve(1), 2], [Promise.reject(new Error("n"))]]).catch(() => "nested"));
  console.log(await rowsOf([[Promise.resolve(1), Promise.reject(new Error("r"))]]).catch(() => "rows"));
  const two = [Promise.resolve(1), Promise.reject(new Error("t"))];
  const late = two[1].catch(() => 8);
  console.log(await two[0], await late);
  const nv = [
    Promise.reject(new Error("x")),
    Promise.reject(new Error("y")),
  ];
  const second = pairOf(nv).catch((x) => x.message);
  const first = firstOf(nv).catch((x) => x.message);
  console.log(await second, await first);
}

main();
