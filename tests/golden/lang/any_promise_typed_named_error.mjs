const api = {
    load: async (n)=>{
        if (n > 5) throw new RangeError("load " + n);
        return n;
    }
};
function reply(n) {
    return {
        body: api.load(n),
        status: 200
    };
}
async function one() {
    return 1;
}
async function strict(p) {
    return await p;
}
async function main() {
    const x = one();
    console.log(await strict(x), await reply(2).body);
    try {
        console.log(await reply(9).body);
    } catch (e) {
        console.log("caught", String(e));
    }
}
main();
