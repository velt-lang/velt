const lib = {
    load (x) {
        if (x === "bad") {
            throw new RangeError("load " + x);
        }
        return x.length;
    }
};
async function numbers(body) {
    return await body();
}
async function main() {
    for (const key of [
        "fine",
        "bad"
    ]){
        try {
            console.log("async", await numbers(async ()=>lib.load(key)));
        } catch (e) {
            console.log("async caught", e.message);
        }
        try {
            console.log("now", await numbers(()=>lib.load(key)));
        } catch (e) {
            console.log("now caught", e.message);
        }
    }
}
main();
