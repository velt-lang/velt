class Store {
    n;
    constructor(n){
        this.n = n;
    }
}
let opening;
let last = null;
let opened = 0;
async function open() {
    opened++;
    await Promise.resolve(0);
    return new Store(opened);
}
function store() {
    opening ??= open().then((s)=>s);
    return opening;
}
async function use(name) {
    const s = await store();
    if (s) {
        s.n += 10;
    }
    return `${name} ${s?.n}`;
}
function after(name) {
    const before = last;
    last = (async ()=>(before ? await before + ">" : "") + name)();
    return last;
}
async function main() {
    console.log(opening === undefined, last === null);
    const all = await Promise.all([
        use("a"),
        use("b"),
        use("c")
    ]);
    console.log(all.join(), opened);
    console.log(store() === opening, (await opening)?.n);
    void after("x");
    void after("y");
    console.log(await after("z"), await last);
    opening = undefined;
    last = null;
    console.log((await store())?.n, opened);
    opening = undefined;
}
main();
