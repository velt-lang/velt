// check: no leaks
// A loop that takes what is known from one variable keeps what is known of the others: a list walk
// with a counter.
class N {
    v = 1;
    next = null;
}
function chain(n) {
    let h = null;
    for (let i = 0; i < n; i++) {
        const x = new N();
        x.v = i;
        x.next = h;
        h = x;
    }
    return h;
}
function count(h) {
    let count = 0;
    let cur = h;
    if (cur === null) {
        return -1;
    }
    while (cur !== null) {
        count++;
        cur = cur.next;
    }
    return count;
}
function words(xs) {
    let last = "a";
    let seen = "none";
    for (const x of xs) {
        last = last.toUpperCase() + (x ?? "-");
        seen = x;
    }
    return last + " " + last.length + " " + (seen === null ? "null" : seen);
}
function many(h) {
    let a = 0;
    let b = "";
    let c = 1;
    let p = h;
    let q = h;
    do {
        a += 1;
        b = b + a;
        c = p ? p.v : null;
        p = p ? p.next : null;
        q = q === null ? null : q.next;
    } while (p);
    return `${a.toFixed(1)} ${b.length} ${c === null ? "null" : c} ${q === null}`;
}
class S {
    total = null;
    cur = null;
    run(h) {
        this.total = 0;
        this.cur = h;
        while (this.cur !== null) {
            this.total++;
            this.cur = this.cur.next;
        }
        return this.total;
    }
}
function nested(h) {
    let rows = 0;
    let cells = 0;
    let r = h;
    while (r) {
        let c = h;
        let inner = "";
        for (; c; c = c.next) {
            cells++;
            inner = inner + c.v;
        }
        rows += inner.length;
        r = r.next;
    }
    return rows.toString() + " " + cells.toFixed(0);
}
console.log(count(chain(3)), count(null), words(["x", null, "y"]), words([null]));
console.log(many(chain(3)), "|", many(null), new S().run(chain(4)), nested(chain(3)));
