class Refused extends Error {
}
function positive(n) {
    if (n < 0) {
        throw new Refused("negative: " + n);
    }
    return n;
}
const f = positive;
let passed = 0;
function walk(n) {
    try {
        return n > 3 ? again(n - 1) : f(n - 3);
    } catch (e) {
        passed++;
        throw e;
    }
}
function again(n) {
    return walk(n);
}
function checked(n) {
    return walk(n);
}
console.log(checked(3));
try {
    checked(2);
} catch (e) {
    console.log("checked", e instanceof Refused, e.message, passed);
}
try {
    f(-4);
} catch (e) {
    console.log("direct", e.message);
}
