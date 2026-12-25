// The arguments of an async function each have a place of their own in its state, also one whose
// parameter is given a value before anything reads it (#5761).

async function numbers(p, q) {
    const a = p * 2;
    q = a + 1;
    await null;
    return a * 1000 + q;
}
async function texts(p, q, r) {
    const a = p + "!";
    r = a;
    await null;
    q = r + q;
    await null;
    return `${a} ${q} ${r}`;
}
async function objects(p, q) {
    const a = p.n;
    q = {
        n: a + 1
    };
    await null;
    q.n++;
    return `${a} ${q.n}`;
}
async function* values(p, q) {
    const a = p;
    q = a * 10;
    yield q;
    await null;
    yield a + q;
}
class Rows {
    async at(row, column, width) {
        const first = row;
        width = first + 100;
        column = width + 1;
        await null;
        return first + column + width;
    }
}
const arrow = async (p, q, r)=>{
    const a = p;
    q = !a;
    r = a ? 1 : 2;
    await null;
    return `${a} ${q} ${r}`;
};
console.log(await numbers(12, 11), await texts("p", "q", "r"), await objects({
    n: 1
}, {
    n: 5
}));
for await (const v of values(3, 4)){
    console.log(v);
}
console.log(await new Rows().at(1, 2, 3), await arrow(true, true, 9));
