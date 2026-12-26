let reads = 0;
const g = {
    v: 1,
    get toJSON () {
        reads++;
        return (k)=>({
                k,
                reads
            });
    }
};
console.log(JSON.stringify(g), reads);
console.log(JSON.stringify({
    x: g
}), reads);
console.log(JSON.stringify([
    g
], null, 1), reads);
console.log(JSON.stringify({
    x: g
}, (k, v)=>v), reads);
console.log(JSON.stringify({
    x: g
}, [
    "x",
    "k"
]), reads);
console.log("%j", g, reads);
const plain = {
    v: 2,
    get toJSON () {
        reads++;
        return 5;
    }
};
console.log(JSON.stringify(plain), reads);
console.log(JSON.stringify([
    plain
], (k, v)=>v), reads);
const typed = {
    v: 1,
    get toJSON () {
        reads++;
        return ()=>"lit";
    }
};
console.log(JSON.stringify(typed), JSON.stringify({
    typed
}), reads);
const throwing = {
    get toJSON () {
        reads++;
        throw new RangeError("read");
    }
};
try {
    console.log(JSON.stringify([
        throwing,
        throwing
    ]));
} catch (e) {
    console.log(String(e), reads);
}
