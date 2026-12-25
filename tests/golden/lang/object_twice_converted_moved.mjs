function moved() {
    const src = {
        height: 5
    };
    const m = src;
    const s = m;
    s.height = 9;
    return s.height;
}
function make() {
    return {
        height: 1
    };
}
function called() {
    const m = make();
    const s = m;
    s.height = 3;
    s.width = 2;
    return s.height + s.width;
}
function sometimes(on) {
    const src = {
        height: 5
    };
    const m = src;
    if (on) {
        const s = m;
        s.height = 2;
        return s.height;
    }
    return 0;
}
console.log(moved(), called(), sometimes(true), sometimes(false));
