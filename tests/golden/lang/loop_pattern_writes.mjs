// A destructuring assignment in a loop writes the fields it names, so a value that may be `null`
// ends what was known of them; `continue` in a `finally` asks a `do` loop's condition (#5830).
let a = "a";
const h = { s: "h" };
if (h.s !== null) {
    for (let i = 0; i < 3; i++) {
        a = i === 1 ? null : "x" + i;
        [a, h.s] = [h.s, a];
        console.log(i, a, h.s);
    }
}
class P {
    l = 1;
    r = 2;
    swap(n) {
        let out = "";
        if (this.l !== null && this.r !== null) {
            for (let i = 0; i < n; i++) {
                ({ x: this.l, y: this.r } = { x: this.r, y: i === 1 ? null : i });
                out += `${this.l} ${this.r} `;
            }
        }
        return out;
    }
    once() {
        if (this.l !== null) {
            this.l = null;
            [this.l, this.r] = [this.r, this.l];
            return `${this.l} ${this.r}`;
        }
        return "none";
    }
}
console.log(new P().swap(4), new P().once());
let n = 0;
do {
    try {
        switch (n % 3) {
            case 0:
                break;
            case 1:
                continue;
        }
    }
    finally {
        console.log("f", n);
        continue;
    }
} while (++n < 5);
