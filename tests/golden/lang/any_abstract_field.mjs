// Node twin of any_abstract_field.velt.
class Shape {
    static area(s) {
        return s.area * 2;
    }
}
class Square extends Shape {
    area = 4;
    name = null;
    scale = (k)=>k * 4;
    sides = 4;
}
class Named extends Square {
}
class Disc extends Shape {
    area = 3;
    name = "disc";
    scale = (k)=>k * 3;
    get sides() {
        return 0;
    }
}
for (const s of [
    new Square(),
    new Named(),
    new Disc()
]){
    const x = s;
    console.log(x.area, x.name, x.scale(2), x.sides, typeof x.scale, "area" in x, Shape.area(s));
    x.area = 10;
    x.name = "n";
    console.log(s.area, s.name, x.area, x.missing);
}
