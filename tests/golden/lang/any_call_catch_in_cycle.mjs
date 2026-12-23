function fails() {
    throw new Error("no");
}
const f = fails;
const go = (n)=>{
    if (n > 0) {
        start(n - 1);
    }
    f();
};
function start(n) {
    try {
        go(n);
    } catch (e) {
        console.log("start", n, e.message);
    }
}
function within(fn) {
    fn();
}
const goIn = (n)=>{
    if (n > 0) {
        startIn(n - 1);
    }
    f();
};
function startIn(n) {
    within(()=>{
        try {
            goIn(n);
        } catch (e) {
            console.log("startIn", n, e.message);
        }
    });
}
start(1);
startIn(2);
try {
    go(0);
} catch (e) {
    console.log("outside", e.message);
}
try {
    f();
} catch (e) {
    console.log("direct", e.message);
}
console.log("goes on");
