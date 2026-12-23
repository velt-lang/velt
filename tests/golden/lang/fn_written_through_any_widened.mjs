const heard = (e) => console.log("heard", e.x);
const two = (e, n) => console.log("two", e.x, n);
const all = { a: () => console.log("a"), b: () => { } };
const self = all;
function press(h) {
    h?.({ x: 1 });
}
const p = { onPress: () => console.log("pressed") };
press(p.onPress);
self.c = heard;
self["d"] = two;
press(all.c);
press(all.d);
const q = { onPress: all.c };
press(q.onPress);
const held = q;
held.onPress = two;
press(q.onPress);
const rows = [{ on: () => console.log("row") }];
const anyRows = rows;
anyRows[0].on = heard;
for (const r of rows) {
    press(r.on);
}
console.log(self.c === all.c);
