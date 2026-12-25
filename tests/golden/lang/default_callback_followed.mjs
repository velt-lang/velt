// A callback parameter that may be null: where its default isn't taken it is what the call passed,
// so handing it to `forEach`, which passes more arguments, hides none of `tick`'s.
const tick = (x) => console.log("tick", x ?? "-");
const t = tick;
t();
function nul(cb = () => console.log("default")) {
    if (cb) {
        [1, 2].forEach(cb);
    }
}
nul();
nul(null);
nul(() => console.log("given"));
function later(n, cb = () => console.log("n", n)) {
    if (cb !== null) {
        [1].forEach(cb);
    }
}
later(1);
later(2, null);
later(3, () => console.log("g"));
class K {
    made = 1;
    constructor(cb = () => console.log("ctor")) {
        if (cb != null) {
            [1].forEach(cb);
        }
    }
}
new K();
new K(() => console.log("k"));
