class Dog {
    name;
    constructor(name){
        this.name = name;
    }
}
class Cat {
    lives;
    constructor(lives){
        this.lives = lives;
    }
}
function chained(h) {
    if (h?.pet instanceof Dog) {
        return "dog " + h.pet.name;
    }
    if (h?.pet instanceof Cat) {
        return "cat " + h.pet.lives;
    }
    return "none " + String(h?.pet) + " " + (h?.rooms ?? "no home");
}
function plain(h) {
    if (h.pet instanceof Dog) {
        return "dog " + h.pet.name;
    }
    if (h.pet instanceof Cat) {
        return "cat " + h.pet.lives;
    }
    return "none " + String(h.pet) + " " + h.rooms;
}
function align(s) {
    if (s?.align === "left") {
        return "l";
    }
    if (s?.align === "right") {
        return "r";
    }
    if (s?.align === null) {
        return "null";
    }
    return typeof s?.align;
}
function plainAlign(s) {
    if (s.align === "left") {
        return "l";
    }
    if (s.align === "right") {
        return "r";
    }
    if (s.align === null) {
        return "null";
    }
    return typeof s.align;
}
function width(s) {
    if (typeof s?.width === "number") {
        return "number";
    } else if (typeof s?.width === "string") {
        return "string";
    }
    return "no width, " + typeof s;
}
function plainWidth(s) {
    if (typeof s.width === "number") {
        return "number";
    }
    if (typeof s.width === "string") {
        return "string";
    }
    return s.width === undefined ? "no width" : "other";
}
const homes = [
    {
        rooms: 1
    },
    {
        rooms: 2,
        pet: new Dog("Rex")
    },
    {
        rooms: 3,
        pet: new Cat(9)
    }
];
console.log(homes.map(plain), homes.map((h)=>chained(h)), chained());
const styles = [
    {},
    {
        align: null
    },
    {
        align: "left",
        width: 3
    },
    {
        align: "right",
        width: "3px"
    }
];
console.log(styles.map(plainAlign), styles.map((s)=>align(s)), align());
console.log(styles.map(plainWidth), styles.map((s)=>width(s)), width());
