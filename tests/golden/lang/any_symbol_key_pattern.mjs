const W = Symbol("w");
const t = {
    id: 1,
    [W]: "ww"
};
const p = new Proxy(t, {});
const k = W;
const k2 = W;
const k3 = W;
const k4 = W;
const { [k]: a1 } = p;
const { [k2]: a2 } = p;
const { [k3]: a3 } = p;
const { [k4]: a4 } = p;
console.log(a1, a2, a3, a4);
const { [k]: b1, ...rb } = t;
console.log(b1, rb);
const read = (n)=>{
    try {
        const { [W]: x } = n;
        return String(x);
    } catch (e) {
        return `${e instanceof TypeError}`;
    }
};
console.log(read(null), read(undefined), read(t), read({
    a: 1
}), read(p));
const inner = (n)=>{
    const { [W]: x = "d", id = 7 } = n;
    return [
        x,
        id
    ];
};
console.log(inner({}), inner(t), inner(p));
