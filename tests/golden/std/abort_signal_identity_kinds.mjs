// Every kind of abort reason is one object per signal, as in Node (#3011): a plain `abort()`'s
// `AbortError`, the string `abort(reason)` gave, an `AbortSignal.timeout`'s `TimeoutError`, and
// an `AbortSignal.any` made after its source was aborted, which has that source's object.
// `throwIfAborted()` throws the same object. Valid TypeScript; prints what Node prints.
const plain = new AbortController();
plain.abort();
const given = new AbortController();
given.abort("why");
const t = AbortSignal.timeout(1);
async function main() {
  await new Promise((resolve) => setTimeout(resolve, 20));
  const any = AbortSignal.any([plain.signal]);
  console.log(plain.signal.reason === plain.signal.reason);
  console.log(given.signal.reason === given.signal.reason);
  console.log(t.reason === t.reason);
  console.log(any.reason === any.reason, any.reason === plain.signal.reason);
  const late = new AbortController();
  late.abort();
  const both = AbortSignal.any([late.signal, t]);
  console.log(both.reason === late.signal.reason, both.reason.name);
  try {
    plain.signal.throwIfAborted();
  } catch (e) {
    console.log(e === plain.signal.reason);
  }
  try {
    t.throwIfAborted();
  } catch (e) {
    console.log(e === t.reason, e.name);
  }
}
main();

// timing: waits past an AbortSignal.timeout to read its reason
