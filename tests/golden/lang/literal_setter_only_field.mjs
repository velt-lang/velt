function fill(s, k) {
    s.v = k;
    s.label = "k" + k;
}
function main() {
    let seen = 0;
    let names = "";
    const s = {
        set v(x) {
            seen += x ?? 0;
        },
        w: 1,
        set label(t) {
            names += (t ?? "?") + ";";
        },
        total() {
            return seen + this.w;
        },
    };
    s.v = 5;
    console.log(seen, s.w, s.total(), s.v, s.label === undefined);
    fill(s, 7);
    fill(s, 30);
    console.log(seen, names, s.v ?? "none");
    const t = {
        get v() {
            return 2;
        },
        set v(x) {
            seen = x ?? -1;
        },
        w: 3,
        total() {
            return this.w;
        },
    };
    t.v = 9;
    console.log(seen, t.v, t.total());
}
main();
