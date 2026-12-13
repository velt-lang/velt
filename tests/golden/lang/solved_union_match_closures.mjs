// The Node twin of tests/golden/lang/solved_union_match_closures.velt; its .out is what Node 22 prints.
class LookupError extends Error {
  code = 404;
}
async function str(s) {
  if (s === "bad") throw new LookupError("missing");
  return s + "!";
}
function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function main() {
  const [b, d] = await Promise.allSettled([str("bad"), sleep(1)]);
  console.log(b.status === "rejected" ? b.reason.message : "-");
  const later = 41;
  const tag = "post";
  let count = 0;
  const f = () => later + 1;
  const g = () => tag + " " + d.status;
  const h = () => {
    count += 1;
    return count;
  };
  console.log(f(), g(), h(), h());
  const go = async (k) => {
    const [e, s] = await Promise.allSettled([str("bad"), sleep(k)]);
    const m = e.status === "rejected" ? e.reason.message : "-";
    const after = () => tag + " " + m + " " + k + " " + s.status;
    return after();
  };
  console.log(await go(1), await go(2));
}
main();
