const w = (x) => String(x);
const nul = (k) => (k === 0 ? null : Promise.resolve());
const und = (k) => (k === 0 ? undefined : Promise.resolve());
const both = (k) => (k === 0 ? null : k === 1 ? undefined : Promise.resolve());
const mixed = (k) => (k === 0 ? null : k === 1 ? 5 : Promise.resolve());
const numNull = (k) => k === 0 ? undefined : k === 1 ? Promise.resolve(null) : Promise.resolve(3);
const numUndefined = (k) => k === 0 ? null : k === 1 ? Promise.resolve(undefined) : Promise.resolve(3);
async function returned(k) {
    return nul(k);
}
async function returnedMixed(k) {
    return mixed(k);
}
async function written(k) {
    return nul(k);
}
async function writtenAwait(k) {
    return await numUndefined(k);
}
async function* yielded(k) {
    yield nul(k);
}
async function generic(p) {
    return await p;
}
class Service {
    p = null;
    async read() {
        return this.p;
    }
}
async function main() {
    const r = await nul(0);
    console.log(r === null, r === undefined, typeof r, r ?? 7);
    for (const k of [0, 1, 2]) {
        console.log("await", w(await nul(k)), w(await und(k)), w(await both(k)), w(await mixed(k)));
        console.log("await", w(await numNull(k)), w(await numUndefined(k)));
        console.log("return", w(await returned(k)), w(await returnedMixed(k)), w(await written(k)), w(await writtenAwait(k)));
        for await (const v of yielded(k)) {
            console.log("yield", w(v));
        }
        console.log("resolve", w(await Promise.resolve(nul(k))), w(await Promise.resolve(mixed(k))));
        console.log("then", w(await Promise.resolve(1).then(() => nul(k))), w(await Promise.resolve(1).then(() => numUndefined(k))));
        console.log("all", await Promise.all([mixed(k), nul(k), numNull(k), numUndefined(k), 4]));
        console.log("settled", await Promise.allSettled([nul(k), numNull(k)]));
        console.log("race", w(await Promise.race([nul(k), nul(k)])), w(await Promise.any([both(k)])));
    }
    const s = new Service();
    console.log(w(await s.read()), w(await generic(null)), w(await generic(null)), w(await generic(nul(1))));
    console.log(await Promise.resolve(1).then(() => null), await Promise.reject(new Error("x")).catch(() => nul(0)));
    const xs = [null, Promise.resolve()];
    console.log(await Promise.all(xs));
    for await (const x of xs) {
        console.log("for", w(x));
    }
}
main();
