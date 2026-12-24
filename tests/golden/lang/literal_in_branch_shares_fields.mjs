function made(i) {
    return {
        kind: "say",
        text: `a string long enough to live on the heap ${i}`,
        images: []
    };
}
function literal(rounds) {
    let pending = [];
    let last = "";
    for(let i = 0; i < rounds; i++){
        const cmd = {
            kind: "say",
            text: `a string long enough to live on the heap ${i}`,
            images: []
        };
        if (cmd.kind === "say") {
            pending.push({
                text: cmd.text,
                images: cmd.images
            });
        }
        last = pending[pending.length - 1].text;
        if (pending.length > 1) {
            pending = [];
        }
    }
    return last;
}
function parsed(rounds) {
    let pending = [];
    let last = "";
    for(let i = 0; i < rounds; i++){
        const cmd = JSON.parse(JSON.stringify(made(i)));
        if (cmd.kind === "say") {
            pending.push({
                text: cmd.text,
                images: cmd.images.slice()
            });
        }
        last = pending[pending.length - 1].text;
        if (pending.length > 1) {
            pending = [];
        }
    }
    return last;
}
async function awaited(rounds) {
    let pending = [];
    let last = "";
    for(let i = 0; i < rounds; i++){
        const cmd = made(i);
        if (cmd.kind === "say") {
            pending.push({
                text: cmd.text,
                images: cmd.images
            });
        }
        await Promise.resolve(0);
        last = pending[pending.length - 1].text;
        if (pending.length > 1) {
            pending = [];
        }
    }
    return last;
}
async function main() {
    console.log(literal(50));
    console.log(parsed(50));
    console.log(await awaited(50));
}
await main();
