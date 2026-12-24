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
let plain;
async function again() {
    plain ??= open();
    const s = await plain;
    s.n += 5;
    if (plain) {
        s.n += (await plain).n;
    }
    plain = open();
    const t = await plain;
    return s.n * 100 + t.n;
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
    console.log(await again(), (await plain)?.n, opened);
    plain = undefined;
    opening = undefined;
}
main();
