const log = [];
function* a(k) { const h = ["h"]; try {
    try {
        if (k === 1)
            return;
        yield 1;
        if (k === 2)
            return;
        yield 2;
    }
    finally {
        log.push("a" + h.length);
        if (k !== 3)
            return;
    }
}
finally {
    log.push("aa");
} }
for (let k = 0; k < 4; k++)
    for (let n = 0; n < 4; n++) {
        log.length = 0;
        const g = a(k);
        for (let j = 0; j < n; j++)
            g.next();
        const r = g.return(7);
        console.log(k, n, r.value, r.done, g.next().done, log.join());
    }
