function mk(name) {
    return {
        name,
        run () {
            return this.name.length;
        }
    };
}
const c = mk("c");
c.next = mk("dd");
console.log(JSON.stringify(c), "next" in c);
for(const k in c){
    console.log(k);
}
const n = c.next;
n.name = "longer";
console.log(c.next.run());
n.next = c;
console.log(n.next?.name, c.next?.name);
delete n.next;
console.log(n.next);
c.later = {
    async go (k) {
        await null;
        return k + 1;
    }
};
console.log(await c.later.go(4));
const l = c;
l.next ??= mk("no");
console.log(l.next.name);
l.next = undefined;
l.next ??= mk("yes");
console.log(l.next.name);
const { next } = l;
console.log(next?.run());
({ next: l.next } = {
    next: mk("four")
});
console.log(l.next?.run());
