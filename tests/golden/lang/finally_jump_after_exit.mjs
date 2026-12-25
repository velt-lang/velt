// check: no leaks
// A `break` or `continue` without a label in a `finally` goes to the loop around the `try`, also
// when a loop or `switch` inside the `try` was left by `throw`, `return` or a labelled jump
// (#5685). What the inner loop held is released once, and so is the error or the value the exit
// carried when the jump discards it.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function returnFor() {
    let log = "";
    for (let i = 0; i < 2; i++) {
        try {
            for (let j = 0; j < 3; j++) {
                log += j;
                if (j === 1) {
                    return "r";
                }
            }
        }
        finally {
            log += "f";
            if (i < 9) {
                continue;
            }
        }
    }
    return log;
}
function throwFor() {
    let log = "";
    for (let i = 0; i < 2; i++) {
        try {
            for (let j = 0; j < 3; j++) {
                log += j;
                if (j === 1) {
                    throw new Error("e");
                }
            }
        }
        finally {
            log += "f";
            if (i < 9) {
                break;
            }
        }
    }
    return log;
}
function throwForOf(n) {
    for (let i = 0; i < 2; i++) {
        try {
            for (const k of [1, 2]) {
                n += k;
                if (n === 4) {
                    throw new Error("e");
                }
            }
        }
        finally {
            if (n % 4 === 0) {
                continue;
            }
        }
    }
    return n;
}
function returnBoxes(boxes) {
    let log = "";
    const kept = [];
    for (const i of [0, 1]) {
        try {
            for (const b of [...boxes, new Box(i)]) {
                kept.push(b);
                const own = new Box(b.v + 1);
                log += own.v;
                if (b.v === 2) {
                    return "r";
                }
            }
        }
        finally {
            log += "f";
            if (i < 9) {
                continue;
            }
        }
    }
    return log + kept.length;
}
function throwSwitch() {
    let log = "";
    for (let i = 0; i < 2; i++) {
        try {
            switch (i) {
                case 0:
                    log += "s";
                    throw new Error("e");
                default:
                    log += "d";
            }
        }
        finally {
            log += "f";
            if (i < 9) {
                break;
            }
        }
    }
    return log;
}
function labelled() {
    let log = "";
    outer: for (let i = 0; i < 2; i++) {
        try {
            for (let j = 0; j < 3; j++) {
                log += j;
                if (j === 1) {
                    continue outer;
                }
            }
        }
        finally {
            log += "f";
            if (i < 9) {
                break;
            }
        }
    }
    return log;
}
// A loop, a `switch` and a `try` of the `finally` block's own are left as anywhere else.
function insideFinally() {
    let log = "";
    let i = 0;
    do {
        i++;
        try {
            while (true) {
                try {
                    if (i === 2) {
                        return "r";
                    }
                    throw new Error("e" + i);
                }
                finally {
                    log += "a";
                    if (i === 1) {
                        break;
                    }
                }
            }
        }
        finally {
            for (const y of [1, 2, 3]) {
                if (y === 1) {
                    continue;
                }
                log += y;
                break;
            }
            switch (i) {
                case 1:
                    log += "S";
                    break;
                default:
                    log += "D";
            }
            if (i < 4) {
                continue;
            }
        }
    } while (i < 3);
    return log;
}
async function awaited() {
    let log = "";
    for (let i = 0; i < 2; i++) {
        try {
            for (let j = 0; j < 3; j++) {
                await null;
                log += j;
                if (j === 1) {
                    throw new Error("e");
                }
            }
        }
        finally {
            await null;
            log += "f";
            if (i < 9) {
                continue;
            }
        }
    }
    return log;
}
function returnBox() {
    for (let i = 0; i < 1; i++) {
        try {
            for (const k of [1]) {
                return new Box(1);
            }
        }
        finally {
            continue;
        }
    }
    return new Box(1);
}
function returnText() {
    for (let i = 0; i < 1; i++) {
        try {
            return "abcdefghijklmnopqrstuvwxyz0123456789" + i;
        }
        finally {
            break;
        }
    }
    return "z";
}
function returnTwice() {
    try {
        return new Box(1);
    }
    finally {
        return new Box(1);
    }
}
function returnOverError() {
    try {
        throw new Error("q");
    }
    finally {
        return new Box(1);
    }
}
function throwTwice() {
    for (let i = 0; i < 1; i++) {
        try {
            try {
                throw new Error("q");
            }
            finally {
                throw new Error("r");
            }
        }
        catch (e) { }
    }
}
function settled() {
    console.log("g1");
    return Promise.resolve(new Box(1));
}
async function started() {
    console.log("g2");
    return new Box(1);
}
function discardedPromise() {
    for (let i = 0; i < 1; i++) {
        try {
            return started();
        }
        finally {
            break;
        }
    }
    return settled();
}
function insideKeepsError() {
    let r = 0;
    for (let i = 0; i < 2; i++) {
        try {
            try {
                throw new Error("a" + i);
            }
            finally {
                for (const x of [1]) {
                    try {
                        throw new Error("b");
                    }
                    finally {
                        break;
                    }
                }
                r++;
            }
        }
        catch (e) {
            r += e.message.length;
        }
    }
    return r;
}
function insideKeepsValue(k) {
    if (k > 5) {
        throw new Error("k");
    }
    try {
        return 1;
    }
    finally {
        for (let q = 0; q < 1; q++) {
            try {
                return 2;
            }
            finally {
                break;
            }
        }
    }
}
function variableChanged() {
    let x = new Box(1);
    x.v = 5;
    try {
        return x;
    }
    finally {
        x = new Box(1);
        x.v = 6;
    }
}
function textKept() {
    let s = "abcdefghijklmnopqrstuvwxyz" + insideKeepsValue(1);
    try {
        return s;
    }
    finally {
        s = s + "!";
        for (;;) {
            try {
                return "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz" + s;
            }
            finally {
                break;
            }
        }
    }
}
function mixedValues(k) {
    for (;;) {
        try {
            if (k === 0) {
                return "s" + k;
            }
            if (k === 1) {
                return { a: "q" + k };
            }
            throw new RangeError("rr");
        }
        finally {
            k++;
            if (k < 3) {
                continue;
            }
            if (k === 3) {
                break;
            }
        }
    }
    return 1;
}
function* closing() {
    try {
        yield new Box(1);
        throw new Error("in");
    }
    finally {
        try {
            throw new Error("x");
        }
        catch (e) {
            console.log(e.message);
        }
    }
}
async function awaitedValues(k) {
    for (;;) {
        try {
            await null;
            if (k % 2 === 0) {
                return "ev" + k;
            }
            throw new Error("od" + k);
        }
        finally {
            await null;
            k++;
            if (k < 4) {
                continue;
            }
            await null;
        }
    }
}
async function main() {
    console.log(returnFor(), throwFor(), throwForOf(1), returnBoxes([new Box(1), new Box(2)]));
    console.log(throwSwitch(), labelled(), insideFinally(), await awaited());
    console.log(returnBox().v, returnText(), returnTwice().v, returnOverError().v);
    throwTwice();
    console.log((await discardedPromise()).v, insideKeepsError(), insideKeepsValue(1), variableChanged().v, textKept());
    try {
        insideKeepsValue(9);
    }
    catch (e) {
        console.log(String(e));
    }
    console.log(mixedValues(0), mixedValues(1), mixedValues(2));
    try {
        mixedValues(5);
    }
    catch (e) {
        console.log(String(e));
    }
    try {
        for (const b of closing()) {
            console.log(b.v);
        }
    }
    catch (e) {
        console.log(String(e));
    }
    for (const b of closing()) {
        break;
    }
    console.log(await awaitedValues(4), await awaitedValues(0).catch((e) => "caught " + e.message));
}
main();
