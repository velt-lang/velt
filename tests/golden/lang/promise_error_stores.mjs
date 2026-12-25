class Failed extends Error {
    code;
    constructor(message, code){
        super(message);
        this.code = code;
    }
}
const parse = (text)=>{
    if (text === "bad") throw new Failed("parse", 7);
    return text.length;
};
const entries = new Map();
const seen = [];
function cell(fetcher, key) {
    function acquire() {
        let p;
        try {
            p = Promise.resolve(fetcher(key, {
                tries: 1
            }));
        } catch (err) {
            seen.push("threw");
            p = Promise.reject(err);
        }
        const entry = {
            key,
            p
        };
        entries.set(key, entry);
        return entry;
    }
    return {
        async value () {
            const entry = acquire();
            return await entry.p;
        }
    };
}
const engine = {
    read (fetcher, key) {
        const made = cell(fetcher, key);
        return {
            value: ()=>made.value()
        };
    }
};
function useData(key, given) {
    let fetcher = typeof given === "function" ? given : undefined;
    fetcher ??= async (arg)=>parse(arg);
    return engine.read(fetcher, key);
}
function lazy(load) {
    let promise = null;
    let error = null;
    function ensure() {
        if (!promise) {
            promise = load().then((n)=>n + 1, (e)=>{
                error = e instanceof Error ? e : new Error(String(e));
                throw error;
            });
        }
        return promise;
    }
    return ()=>ensure();
}
let settled = 0;
const collector = {
    add (p) {
        void p.finally(()=>{
            settled++;
        }).catch(()=>{});
    }
};
function show(e) {
    return e instanceof Failed ? `${e.name} ${e.message} ${e.code}` : String(e);
}
async function main() {
    console.log(await useData("four").value());
    try {
        console.log(await useData("bad").value());
    } catch (e) {
        console.log("rejected:", show(e));
    }
    const throwing = (arg)=>{
        throw new Failed(arg, 1);
    };
    try {
        console.log(await useData("now", throwing).value());
    } catch (e) {
        console.log("thrown:", show(e));
    }
    const good = lazy(async ()=>1);
    const bad = lazy(async ()=>parse("bad"));
    collector.add(good());
    collector.add(bad());
    console.log(await good());
    try {
        console.log(await bad());
    } catch (e) {
        console.log("lazy:", show(e));
    }
    await new Promise((done)=>setTimeout(done, 1));
    console.log(settled, entries.size, seen.join(","));
}
main();
