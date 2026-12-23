class Lists {
    list;
    given;
    start = null;
    text = null;
    map;
    n = null;
    constructor(given) {
        this.list ??= [];
        this.list.push(1);
        this.given = given;
        this.given ??= [];
        this.given.push(2);
        this.start ||= { x: 3 };
        this.start.x++;
        this.text ||= "abc";
        this.map ??= new Map();
        this.map.set("k", 5);
        this.n ||= 4;
        const n = this.n;
        console.log(this.list.length, this.given.join(), this.start.x, this.text.length, this.map.size, n);
        this.given &&= [...this.given, 6];
        this.given ??= [7];
        console.log(this.given.join());
    }
}
new Lists(null);
new Lists([8, 9]);
class Base {
    items = null;
}
class Derived extends Base {
    own;
    constructor(own, more) {
        super();
        this.items ??= ["base"];
        this.items.push("derived");
        this.own = own;
        if (more) {
            this.own ??= { x: 1 };
            this.own.x += 10;
        }
        const later = () => {
            this.own ??= { x: 100 };
            return this.own.x;
        };
        console.log(this.items.join(), later(), later());
    }
}
new Derived(null, true);
new Derived(null, false);
new Derived({ x: 5 }, true);
