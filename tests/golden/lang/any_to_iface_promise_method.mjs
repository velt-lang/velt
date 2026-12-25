function provide(load, check) {
    const loaded = load().then((v)=>{
        console.log("loaded", v);
    });
    return {
        name: "net",
        refresh: ()=>loaded,
        size: ()=>{
            check();
            return Promise.resolve(4);
        },
        text: async (n)=>{
            const v = await load();
            return `${n}:${v}`;
        }
    };
}
const held = {
    provide
};
async function use(what, load) {
    const s = held.provide(load, ()=>1);
    try {
        await s.refresh();
        console.log(what, "refreshed", s.name);
    } catch (e) {
        console.log(what, "refresh:", e.message);
    }
    console.log(what, await s.size());
    try {
        console.log(what, await s.text(2));
    } catch (e) {
        console.log(what, "text:", e.message);
    }
    await s.refresh().then(()=>console.log(what, "then"), (e)=>console.log(what, "rejected:", e.message));
}
async function main() {
    await use("good", async ()=>"page");
    await use("bad", async ()=>{
        await null;
        throw new Error("no net");
    });
}
main();
