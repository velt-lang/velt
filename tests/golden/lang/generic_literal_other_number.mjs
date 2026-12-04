// The Node twin of tests/golden/lang/generic_literal_other_number.velt; its .out is what Node 22 prints.
function computed(fn, initial) {
    return initial;
}
function lit(initial, fn) {
    return initial;
}
function pair(a, b, fn) {
    return b;
}
function maybe(a, fn) {
    return fn();
}
function apply(init, f) {
    return f(init);
}
class Box {
    fn;
    init;
    constructor(fn, init) {
        this.fn = fn;
        this.init = init;
    }
}
class Calc {
    m(init, fn) {
        return init;
    }
}
function main() {
    const x = 3;
    const y = 4;
    const u = 1;
    const a = computed(() => x * 2, 0);
    const b = lit(0, () => x * 2);
    const c = lit(-1, () => x);
    const d = new Box(() => x, 7).init;
    const e = new Calc().m(8, () => x);
    const f = pair(1, 2, () => x);
    const g = computed(() => y, 9);
    const h = maybe(0, () => x);
    console.log(a, b, c, d, e, f, g, h, a + x);
    const k = computed(() => 2.5, 0);
    const m = apply(0, (v) => v + 1);
    const n = lit(0.5, () => 1.5);
    const p = computed(() => u, 300);
    const q = computed(() => u, -1);
    console.log(k, m, n, p, q);
}
main();
