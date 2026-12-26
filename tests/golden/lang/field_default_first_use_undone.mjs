// Node twin of field_default_first_use_undone.velt.
class First {
    look = lookThere;
    count = countThere;
    loop = loopThere;
}
async function lookThere(n) {
    try {
        return await box().run(n);
    } catch (e) {
        return -1;
    }
}
class Box {
    run = async (n)=>n + 1;
}
function box() {
    if (new Later().now !== 12) {
        throw new Error("clock");
    }
    return new Box();
}
class Later {
    #clock = ()=>24 / 2;
    get now() {
        return this.#clock();
    }
}
function countThere(n) {
    try {
        return runs().run(n);
    } catch (e) {
        return -1;
    }
}
function runs() {
    const m = made(3);
    if (m.plus(1) !== 6) {
        throw new Error("made");
    }
    return {
        run (n) {
            return n + 10;
        }
    };
}
function made(n) {
    class Inner {
        times = 7;
        plus = (k)=>k + 5;
    }
    return new Inner();
}
function loopThere(n) {
    let last = null;
    let sum = 0;
    for(let i = 0; i < n; i++){
        if (last !== null) {
            sum += last;
        }
        last = new InLoop().at(i);
    }
    return sum;
}
class InLoop {
    #by = (x)=>x * 3 + 1;
    at(n) {
        return this.#by(n);
    }
}
console.log(new Later().now, made(2).plus(4), made(2).times, new InLoop().at(1));
const first = new First();
console.log(await first.look(2), first.count(2), first.loop(4));
