class Bad extends Error {
}
function check(n) {
    if (n > 90) {
        throw new Bad("big");
    }
    return n <= 0 ? 0 : size(n - 1);
}
function total(n) {
    return ({
        get b () {
            return 1;
        },
        add (q) {
            return q + check(n);
        }
    }).add(1);
}
const size = (n)=>{
    return ({
        get v () {
            return total(n - 1);
        }
    }).v;
};
console.log(size(2), total(1), check(2));
function check2(n) {
    if (n === 3) {
        throw new Bad("three");
    }
    try {
        return size2(n - 1);
    } catch (e) {
        return -1;
    }
}
function total2(n) {
    const o = {
        a: 1,
        get b () {
            return this.a;
        },
        add (q) {
            return q + check2(n);
        }
    };
    return o.add(o.b);
}
const size2 = (n)=>{
    if (n <= 0) {
        return 0;
    }
    return ({
        get v () {
            return total2(n - 1);
        }
    }).v;
};
console.log(size2(2), total2(1), check2(2));
