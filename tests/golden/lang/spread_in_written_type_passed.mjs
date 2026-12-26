function main() {
    const n = {
        b: 3
    };
    const get = (v)=>v.a;
    const passed = {
        a: 2,
        ...n
    };
    console.log(get(passed), passed);
    const all = [];
    const pushed = {
        a: 3,
        ...n
    };
    all.push(pushed);
    console.log(all.length, all[0].a);
}
main();
