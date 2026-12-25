const mk = (n)=>n > 0 ? {
        a: n,
        b: 1
    } : {
        a: n
    };
console.log(mk(1), [
    mk(0)
], n(3), n(-3));
function n(k) {
    return k > 0 ? {
        a: k
    } : k < -5 ? null : {
        a: k,
        b: 2
    };
}
const c = [
    1
].length > 0;
let x = c ? {
    a: 1
} : {
    a: 2,
    b: 2
};
console.log(x, JSON.stringify(x));
x = !c ? {
    a: 1
} : {
    a: 2,
    b: 2
};
console.log(x, Object.keys(x));
