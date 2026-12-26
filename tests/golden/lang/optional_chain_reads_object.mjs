class Node {
    n;
    next;
    constructor(n){
        this.n = n;
    }
    add(k) {
        return this.n + k;
    }
    sum() {
        return this.next?.add(this.next.n + this.n) ?? this.n;
    }
}
function last(xs) {
    return xs?.[xs.length - 1];
}
function dotted(s) {
    return s?.slice(0, s.length - 1).padEnd(s.length, ".");
}
function parts(o) {
    const end = o?.list?.[o.list.length - 1];
    const from = o?.list?.slice(o.start).join("+");
    const text = o?.text?.substring(o.text.indexOf("b"), o.text.length + o.start);
    return `${o?.scale(o.start)} ${end} ${from} ${text}`;
}
function offsets(xs) {
    return xs?.map((x, i)=>x + xs.length * i);
}
function optionalCall(o) {
    return o?.f?.(o.k) ?? -1;
}
function padded(s) {
    return s?.padEnd(5, s === "" ? "e" : "x") ?? "none";
}
function digits(x) {
    return typeof x === "string" ? x : x?.toFixed(x > 1 ? 1 : 2) ?? "none";
}
function replaced(o) {
    const clear = ()=>{
        o.text = undefined;
        return "!";
    };
    return o.text?.concat(clear(), String(o.text)) ?? "none";
}
let current = {
    words: [
        "a",
        "b"
    ],
    at: 1
};
function word() {
    return current?.words[current.at] ?? "none";
}
const item = {
    list: [
        1,
        2,
        3
    ],
    start: 1,
    text: "abc",
    scale: (by)=>by * 10
};
console.log(last([
    1,
    2
]), last([
    7
]), last(undefined), dotted("abc"), dotted(null));
console.log(parts(item), "|", parts({
    start: 2,
    scale: ()=>0
}), "|", parts());
console.log(offsets([
    1,
    1,
    1
]), offsets());
console.log(optionalCall({
    f: (x)=>x + 1,
    k: 4
}), optionalCall({
    k: 1
}), optionalCall());
console.log(padded(""), padded("abc"), padded(undefined));
console.log(digits("s"), digits(2), digits(0.5), digits(undefined));
console.log(replaced({
    text: "t"
}), replaced({}));
console.log(word());
current = null;
console.log(word());
const node = new Node(1);
node.next = new Node(5);
console.log(node.sum(), node.next.sum());
