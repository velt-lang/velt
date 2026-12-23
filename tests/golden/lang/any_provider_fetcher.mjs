// The shape of sigx's `useData` on the server: a provider function in an object's field, called
// through `any` with a fetcher of another function type and options with a default.
const PENDING = Object.freeze({ state: "pending", value: undefined, loading: true });
const jobs = [];
function serverUseAsync( key, fetcher, options = {}) {
  if (key === null || options.server === false) return PENDING;
  const cache = this.__ssrCtx;
  let value = undefined;
  let loading = true;
  const ac = new AbortController();
  jobs.push(fetcher({ signal: ac.signal }).then((v) => { value = v; loading = false; cache.done.push(key); }));
  return {
    get state() { return loading ? "pending" : "ready"; },
    get value() { return value; },
    get hasValue() { return !loading; },
    get loading() { return loading; },
    get error() { return null; },
    refresh: () => Promise.resolve(),
  };
}
const ctx = { done: [] };
const init = { el: null, __ssrCtx: ctx, __ssrId: 1, _useAsync: serverUseAsync, tag: undefined };
let instance = init;
function useData (key, fetcher, options) {
  if ((instance)._useAsync) {
    return (instance)._useAsync(key, (c) => fetcher(key, c), options ?? {});
  }
  throw new Error("no provider");
}
async function main() {
  const a = useData("n", async (raw, c) => { await null; return { id: 7, raw, aborted: c.signal.aborted }; });
  const b = useData("s", async () => "text");
  const c = useData("off", async () => 1, { server: false });
  console.log(a.state, a.value, b.loading, c.state, c.value);
  await Promise.all(jobs);
  console.log(a.state, a.value?.id, a.value?.raw, a.value?.aborted, b.value, ctx.done.join());
}
main();
