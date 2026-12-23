async function add(a, b = 2) {
    return `add ${a + b}`;
}
const px = new Proxy(add, {
    apply (t, self, args) {
        if (args.length > 3) {
            throw new Error("many");
        }
        return t(...args);
    }
});
async function main() {
    const xs = [
        1,
        2,
        3,
        4,
        5
    ];
    for(let i = 0; i < 3; i++){
        try {
            console.log(await px(...xs));
        } catch (e) {
            console.log(e.message);
        }
    }
    console.log(await px(1, 2));
}
main();
