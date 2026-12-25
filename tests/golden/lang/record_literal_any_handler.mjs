const heard = (e) => console.log(e.x);
const all = { a: () => console.log("a"), b: () => { } };
const self = all;
const n = Object.keys(self).length;
console.log(Object.keys(all).join());
function press(h) {
    h?.({ x: 1.0 });
}
const p = { onPress: () => console.log("pressed") };
press(p.onPress);
heard({ x: 2.0 });
