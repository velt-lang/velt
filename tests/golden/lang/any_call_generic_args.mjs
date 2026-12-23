const lib = {
    load (x) {
        if (x === "bad") {
            throw new RangeError("load " + x);
        }
        return x.length;
    }
};
function now(body) {
    return body();
}
async function awaited(body) {
    return await body();
}
function passed(body) {
    return body();
}
async function either(body) {
    return await body();
}
async function numbers(body) {
    return await body();
}
async function retry(times, body) {
    for(let n = 1;; n++){
        try {
            return await body(n);
        } catch (e) {
            console.log("  try", n, e.message);
            if (n === times) {
                throw e;
            }
        }
    }
}
class Queue {
    names = [];
    async add(name, job) {
        this.names.push(name);
        return await job(name);
    }
}
async function attempt(name, f) {
    try {
        console.log(name, await f());
    } catch (e) {
        console.log(name, "caught", e.message);
    }
}
async function main() {
    const queue = new Queue();
    for (const key of [
        "fine",
        "bad"
    ]){
        try {
            console.log("now", now(()=>lib.load(key)));
        } catch (e) {
            console.log("now caught", e.message);
        }
        try {
            now(()=>{
                lib.load(key);
            });
            console.log("statement");
        } catch (e) {
            console.log("statement caught", e.message);
        }
        await attempt("awaited", async ()=>await awaited(async ()=>lib.load(key)));
        await attempt("typed", async ()=>await awaited(async ()=>lib.load(key)));
        await attempt("passed", async ()=>await passed(async ()=>lib.load(key)));
        await attempt("plain", async ()=>await passed(()=>Promise.resolve(lib.load(key))));
        await attempt("either", async ()=>await either(async ()=>lib.load(key)));
        await attempt("either now", async ()=>await either(()=>lib.load(key)));
        await attempt("either typed", async ()=>await either(()=>lib.load(key)));
        await attempt("numbers", async ()=>await numbers(async ()=>lib.load(key)));
        await attempt("retry", async ()=>await retry(2, async (n)=>lib.load(key) + n));
        await attempt("queue", async ()=>await queue.add(key, async (k)=>lib.load(k)));
    }
    console.log(now(()=>{
        try {
            return lib.load("bad");
        } catch (e) {
            return -1;
        }
    }));
    console.log(await either(()=>"text"), queue.names);
}
main();
