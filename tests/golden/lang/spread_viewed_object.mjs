const proxy = new Proxy({
    a: 1
}, {});
console.log(proxy.a);
function merge(a, b) {
    return {
        ...a,
        ...b
    };
}
function show(s) {
    console.log(s.width, s.height, s.label, Object.keys(s).join());
}
function rest(s) {
    const { width, ...others } = s;
    console.log(width, others.height, others.label, Object.keys(others).join());
}
class Box {
    style;
    constructor(props){
        this.style = {
            width: 0,
            ...props.style
        };
    }
    grow() {
        this.style.width = (this.style.width ?? 0) + 1;
    }
}
async function later(s) {
    await null;
    return {
        label: "later",
        ...s
    };
}
async function main() {
    const wide = {
        width: 3
    };
    wide.width = 4;
    const small = {
        height: 5.0
    };
    const named = {
        label: "n",
        height: 1
    };
    show(merge(wide, small));
    show(merge(small, wide));
    show(merge(small, named));
    show(merge(named, small));
    rest(small);
    rest(named);
    rest(wide);
    const box = new Box({
        style: small,
        id: 1
    });
    box.grow();
    show(box.style);
    const plain = new Box({
        id: 1
    });
    plain.grow();
    show(plain.style);
    show(await later(small));
    show(await later(named));
    const higher = (s)=>({
            ...s,
            height: 9
        });
    console.log(higher(small).height, higher(named).label, small.height, named.height);
    const list = [
        small,
        named,
        wide
    ];
    for (const s of list)show({
        ...s,
        width: 7
    });
    console.log(JSON.stringify(list.map((s)=>({
            ...s
        }))));
    const view = small;
    const copy = {
        ...view
    };
    copy.height = 100;
    view.height = 6;
    console.log(small.height, view.height, copy.height, copy);
    small.height = 7;
    console.log({
        ...view
    }.height);
}
main();
