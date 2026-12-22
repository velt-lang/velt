// The shape of sigx's `useData` provider: a method called through `any`, which takes options typed
// as an interface and a `Record` and gives an object with getters (#5483).
class Host {
  _useAsync(key, fetcher, options) {
    let value; let done = false; const p = fetcher().then((v) => { value = v; done = true; return v; });
    return { get value() { return value; }, get loading() { return !done; }, get state() { return done ? 'ready' : 'pending'; }, key, on: options.server !== false, promise: p };
  }
}
async function main() {
  const inst = new Host();
  const options = undefined;
  const r = (inst)._useAsync('k', async () => 'data', options ?? {});
  console.log(r.value, r.loading, r.state, r.key, r.on);
  await r.promise;
  console.log(r.value, r.loading, r.state);
  const s = (inst)._useAsync('s', async () => 'x', { server: false });
  console.log(s.on, s.state);
}
main();
