// An assignment evaluates the object of a member once, also where its value is used, and that value
// is what was assigned (#5549): `ob` gives another object each time it is read, and `next` puts
// another one in `field`.

const log = [];
class Item {
    id;
    n = 1;
    s = "x";
    o = null;
    any = 1;
    keys = {
        k: 1
    };
    constructor(id){
        this.id = id;
    }
    text() {
        return `${this.id}: ${this.n} ${this.s} ${this.o} ${this.any} ${this.keys["k"]}`;
    }
}
class Holder {
    items = [
        new Item(0),
        new Item(1),
        new Item(2)
    ];
    field;
    #own = new Item(9);
    reads = 0;
    constructor(){
        this.field = this.items[0];
    }
    get ob() {
        log.push("ob");
        return this.items[this.reads++ % 3];
    }
    get key() {
        log.push("key");
        return "k";
    }
    get next() {
        log.push("next");
        this.field = this.items[2];
        return 5;
    }
    show(what, value) {
        console.log(what, value, log.join(), "|", this.items.map((i)=>i.text()).join(", "), this.field.id);
        log.length = 0;
        this.reads = 0;
        this.field = this.items[0];
    }
    values() {
        const v1 = this.ob.n = 8;
        this.show("=", v1);
        const v2 = this.ob.n += 2;
        this.show("+=", v2);
        const v3 = this.ob.n |= 1;
        this.show("|=", v3);
        const v4 = this.ob.n &&= 7;
        this.show("&&=", v4);
        const v5 = this.ob.n ||= 6;
        this.show("||=", v5);
        const v6 = this.ob.o ??= 5;
        this.show("??=", v6);
        const v7 = this.ob.s = "a";
        this.show("s =", v7);
        const v8 = this.ob.s += "b";
        this.show("s +=", v8);
        const v9 = this.ob.any = this.next;
        this.show("any =", v9);
        const v10 = this.ob.any += 1;
        this.show("any +=", v10);
        const v11 = this.ob.n++;
        this.show("n++", v11);
        const v12 = --this.ob.n;
        this.show("--n", v12);
        const v13 = this.ob.keys.k += 3;
        this.show("key +=", v13);
        const chained = this.items[1].n = this.ob.n = 4;
        this.show("chain", chained);
    }
    replaced() {
        const v14 = this.field.n = this.next;
        this.show("field =", v14);
        const v15 = this.field.n += this.next;
        this.show("field +=", v15);
        const v16 = this.field.n &&= this.next;
        this.show("field &&=", v16);
        const v17 = this.field.s += this.next;
        this.show("field s", v17);
        console.log(this.#own.n = this.next, this.#own.n += this.next, this.#own.text());
        log.length = 0;
    }
    statements() {
        this.ob.n = 1;
        this.ob.n += this.next;
        this.ob.n ||= 3;
        this.show("members", 0);
        this.ob.keys.k += 1;
        this.ob.keys["k"] |= 8;
        this.ob.keys.k++;
        this.show("keys", 0);
        this.field.keys[this.key] += 2;
        this.field.keys[this.key]--;
        this.items[1].keys[this.key] += 2;
        this.show("computed keys", 0);
    }
}
const h = new Holder();
h.values();
h.replaced();
h.statements();
