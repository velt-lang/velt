// An `AbortSignal.any` whose source aborts after it was made has that source's reason object, as
// in Node (#3011): read before or after the source's own, through an `any` of an `any`, and for
// the source that aborted first when more than one has. `fetch` with an aborted signal rejects
// with the signal's reason. Valid TypeScript; prints what Node prints.
async function main() {
  const c = new AbortController();
  c.abort();
  try {
    await fetch("http://127.0.0.1:1/", { signal: c.signal });
  } catch (e) {
    console.log("fetch", e === c.signal.reason);
  }

  const late = new AbortController();
  const any = AbortSignal.any([late.signal]);
  late.abort();
  console.log("any first", any.reason === late.signal.reason, any.reason === any.reason);

  const other = new AbortController();
  const any2 = AbortSignal.any([other.signal]);
  other.abort();
  const own = other.signal.reason;
  console.log("source first", any2.reason === own);

  const a = new AbortController();
  const b = new AbortController();
  const outer = AbortSignal.any([AbortSignal.any([a.signal, b.signal])]);
  b.abort("b first");
  a.abort("a later");
  console.log("nested", outer.reason, outer.reason === b.signal.reason);

  const x = new AbortController();
  const y = new AbortController();
  const both = AbortSignal.any([x.signal, y.signal]);
  y.abort();
  x.abort();
  console.log("second source", both.reason === y.signal.reason, both.reason === x.signal.reason);

  const t = AbortSignal.timeout(5);
  const anyT = AbortSignal.any([new AbortController().signal, t]);
  await new Promise((resolve) => setTimeout(resolve, 30));
  console.log("timeout", anyT.reason === t.reason, anyT.reason.name);
}
main();

// timing: waits past an AbortSignal.timeout to read its reason
