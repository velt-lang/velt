function reconcile(self, next) {
    for (const key of Reflect.ownKeys(next)) {
        if (Reflect.get(self, key) !== Reflect.get(next, key)) {
            Reflect.set(self, key, Reflect.get(next, key));
        }
    }
}
function box(onPress) {
    onPress?.({ x: 1 });
}
const log = [];
const props = {
    label: "a",
    onPress: () => {
        log.push("first");
    },
    onMove: (e) => {
        log.push("move " + e.x);
    },
};
box(props.onPress);
reconcile(props, {
    label: "b",
    onPress: () => {
        log.push("second");
    },
});
box(props.onPress);
reconcile(props, {
    label: "c",
    onPress: (e) => {
        log.push("third " + e.x);
    },
});
box(props.onPress);
box(props.onMove);
console.log(props.label, log.join());
const next = { label: "d", onPress: (e) => log.push("fourth " + e.x) };
reconcile(props, next);
box(props.onPress);
reconcile(props, {
    label: "e",
    onPress: (...all) => log.push("fifth " + JSON.stringify(all)),
});
box(props.onPress);
console.log(props.label, log.slice(4).join());
