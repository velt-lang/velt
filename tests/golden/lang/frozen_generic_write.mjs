// The Node twin of tests/golden/lang/frozen_generic_write.velt.
function set(x, t) {
    try {
        x.tag = t;
        return "written";
    } catch (e) {
        return e.message;
    }
}
function fixed(x, t) {
    try {
        x.more = t;
        return "written";
    } catch (e) {
        return e.message;
    }
}
class Holder {
    box;
    constructor(box){
        this.box = box;
    }
    put(t) {
        try {
            this.box.tag = t;
            return "written";
        } catch (e) {
            return e.message;
        }
    }
}
const frozen = Object.freeze({
    items: [
        1
    ],
    tag: 3
});
console.log(set(frozen, 9), frozen.tag);
const holder = new Holder(frozen);
console.log(holder.put(5), frozen.tag, holder.box === frozen);
const free = {
    items: [],
    tag: 1
};
console.log(set(free, 2), free.tag, new Holder(free).put(4), free.tag);
const text = {
    items: [],
    tag: "a"
};
console.log(set(text, "b"), text.tag, new Holder(text).put("c"), text.tag);
const kept = Object.freeze({
    items: [
        "i"
    ],
    tag: "t"
});
console.log(fixed(kept, "u"), kept.more, fixed({
    items: [],
    tag: "v"
}, "w"));
