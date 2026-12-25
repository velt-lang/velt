const show = (l, u)=>console.log(l, u.href, `[${u.search}]`, `[${u.searchParams.toString()}]`);
const u = new URL("https://api.example/items?page=1#top");
u.searchParams.set("page", "2");
u.searchParams.append("q", "a b");
show("set", u);
const p = u.searchParams;
console.log(p === u.searchParams, p.size);
p.append("q", "é&=");
show("append", u);
p.sort();
p.delete("q", "a b");
show("delete", u);
u.search = "?b=2&a=%20x y";
show("search", u);
console.log([
    ...p
].map(([k, v])=>`${k}=${v}`).join("|"));
p.sort();
show("sort", u);
u.href = "http://other/x?z=1";
show("href", u);
console.log(p.get("z"), p === u.searchParams);
p.append("w", "1");
show("after href", u);
u.search = "";
console.log(p.size);
show("cleared", u);
p.append("n", "1");
p.delete("n");
show("none", u);
const bare = new URL("http://h?x");
bare.searchParams.get("x");
show("read", bare);
bare.searchParams.delete("q");
show("bare", bare);
const a = new URL("http://h/?a=1");
const b = new URL(a.href);
a.searchParams.set("a", "2");
console.log(a.href, b.href);
function held() {
    const t = new URL("http://gone/?k=v");
    return t.searchParams;
}
const h = held();
h.append("l", "m");
console.log(h.toString());
const mark = new URL("http://h/??a=1");
show("mark", mark);
mark.searchParams.append("b", "2");
show("mark", mark);
mark.search = "??c";
show("mark", mark);
mark.searchParams.sort();
show("mark", mark);
const alone = new URLSearchParams("a=1");
alone.set("a", "3");
console.log(alone.toString());
const x = new URL("http://any/?a=1");
x.searchParams.set("a", "9");
console.log(x.href, x.searchParams === x.searchParams);
const m = new URL("mailto:a@b.c");
m.searchParams.append("subject", "hi you");
console.log(m.href);
console.log(u, p);
const list = [
    new URL("http://l/1"),
    new URL("http://l/2")
];
for (const l of list){
    l.searchParams.set("i", l.pathname);
}
console.log(list.map(String).join(" "));
class Mine extends URL {
    get tag() {
        return this.searchParams.get("t") ?? "-";
    }
}
const mine = new Mine("http://s/?t=1");
mine.searchParams.set("t", "2");
console.log(mine.tag, mine.href);
async function ask(q) {
    await null;
    q.searchParams.set("async", "1");
    return q.href;
}
const w = new URL("http://h/p?a=1&b=2");
w.searchParams.set("a", w.searchParams.get("b") ?? "");
w.searchParams.set("c", w.href);
console.log(w.href.length, [
    w.href.length,
    w.searchParams.get("a"),
    w.pathname
].join());
for (const [k, v] of w.searchParams.entries()){
    if (k === "b") {
        w.searchParams.delete("a");
    }
    console.log(k, v.length);
    if (k === "b") {
        break;
    }
}
function read(q) {
    return q.searchParams.get("b") ?? "none";
}
function both(q, r) {
    q.searchParams.set("z", r.searchParams.get("b") ?? "");
    return r.href;
}
console.log(read(w), both(w, w).length);
const f = ()=>w.searchParams.get("z");
console.log(f());
class Req {
    url;
    constructor(s){
        this.url = new URL(s);
    }
    q(n) {
        return this.url.searchParams.get(n) ?? "-";
    }
    add(n) {
        this.url.searchParams.append(n, this.q("k") + this.url.search);
        return this;
    }
}
console.log(new Req("http://r/?k=1").add("n").add("m").url.href);
const urls = new Map([
    [
        "a",
        new URL("http://m/?x=1")
    ]
]);
urls.get("a")?.searchParams.set("x", "2");
console.log(urls.get("a")?.href);
const { searchParams } = new URL("http://d/?x=1");
searchParams.append("y", "2");
console.log(searchParams.toString());
const { searchParams: sp, href } = w;
console.log(sp.size, href.length);
function withQuery(base, q) {
    const r = new URL(base);
    Object.entries(q).forEach(([k, v])=>r.searchParams.set(k, v));
    return r.toString();
}
console.log(withQuery("http://w/x?k=0", {
    k: "1",
    l: "a/b"
}));
const frozen = new URL("http://z/?a=1");
console.log(frozen.searchParams.get("a"));
const t = new URL("http://t/?n=0");
async function bump() {
    for(let i = 0; i < 3; i++){
        await null;
        t.searchParams.set("n", String(Number(t.searchParams.get("n")) + 1));
    }
}
Promise.all([
    bump(),
    bump()
]).then(()=>{
    console.log(t.href);
    return ask(u);
}).then((r)=>console.log(r, u.searchParams.get("async")));
