class Tagged {
    name;
    tags;
    constructor(name, tags){
        this.name = name;
        this.tags = tags;
    }
    toString() {
        try {
            return this.tags.map((t)=>t + this.name).join();
        } catch (e) {
            return "caught " + e.message;
        }
    }
}
const kept = [];
class Keeper {
    of;
    constructor(of){
        this.of = of;
    }
    toString() {
        kept.push(()=>"kept " + this.of.name);
        return "keeper";
    }
}
class Fault extends Error {
    of;
    constructor(of){
        super(), this.of = of;
    }
    get message() {
        try {
            return [
                "in "
            ].map((t)=>t + this.of.name).join();
        } catch (e) {
            return "caught in message: " + e.message;
        }
    }
}
function live(o, bad) {
    return new Proxy(o, {
        get (t, k) {
            if (k === bad) throw new RangeError("no " + String(k));
            return t[k];
        }
    });
}
const plain = new Tagged("ann", [
    "x",
    "y"
]);
console.log(String(plain), String(live(plain, "gone")));
console.log(String(live(plain, "name")));
console.log(String(live(plain, "tags")));
console.log(String(new Keeper(live(plain, "name"))), String(new Keeper(plain)));
for (const f of kept){
    try {
        console.log(f());
    } catch (e) {
        console.log(e instanceof RangeError, e.message);
    }
}
console.log(new Fault(live(plain, "name")).message, new Fault(plain).message);
