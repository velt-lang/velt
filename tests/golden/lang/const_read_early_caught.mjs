"use strict";
function on(f) { return String(f("7")); }
function make(f) { return f(); }
function main() {
    const early = () => late.n;
    let out = "none";
    const late = make(() => {
        try {
            out = String(early());
        }
        catch (e) {
            out = "caught " + String(e);
        }
        return { n: 1 };
    });
    console.log(out, early());
    console.log(on((s) => { if (early() > 5) {
        return "";
    } return s + "!"; }));
    const read = (k) => { try {
        return k + early();
    }
    catch (e) {
        return k + e.name;
    } };
    console.log(read("a"));
}
main();
