class Base {
    id = 1;
}
class Box extends Base {
    items;
    constructor(items){
        super(), this.items = items;
    }
    async load(i) {
        if (i >= this.items.length) {
            throw new Error("no item " + i);
        }
        return this.items[i];
    }
    first() {
        if (this.items.length === 0) {
            throw new RangeError("empty");
        }
        return this.items[0];
    }
    map(f) {
        return new Box(this.items.map((x)=>f(x)));
    }
}
class Pair extends Box {
    other;
    k2 = "k";
    constructor(a, other){
        super(a), this.other = other;
    }
}
function make(k) {
    if (k === 0) {
        return new Box([
            1,
            2
        ]);
    }
    if (k === 1) {
        return new Box([]);
    }
    if (k === 2) {
        return new Pair([
            "p"
        ], {
            q: 4
        });
    }
    return new Pair([
        7
    ], [
        "o"
    ]);
}
async function main() {
    for(let k = 0; k < 4; k++){
        const x = make(k);
        try {
            console.log(k, x.first());
        } catch (e) {
            console.log(k, e.name, e.message);
        }
        try {
            console.log(k, await x.load(0), await x.load(1));
        } catch (e) {
            console.log(k, e.message);
        }
        console.log(x.other, x["other"]?.q);
        if (x.k2 !== undefined) {
            x.k2 = "w";
        }
        console.log(x.k2);
    }
}
main();
