class A {
    go() {}
    toString() {
        return "A!";
    }
}
function j(xs) {
    return xs.join("+");
}
const gs = [
    new A()
];
console.log(j(gs), j([
    1,
    2
]));
