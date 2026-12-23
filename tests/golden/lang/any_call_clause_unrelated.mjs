class Coded extends Error {
    code;
    constructor(code){
        super("coded");
        this.code = code;
    }
}
var Level = /*#__PURE__*/ function(Level) {
    Level[Level["Low"] = 1] = "Low";
    Level[Level["High"] = 5] = "High";
    return Level;
}(Level || {});
var Name = /*#__PURE__*/ function(Name) {
    Name["First"] = "first";
    Name["Second"] = "second";
    return Name;
}(Name || {});
function boom(n) {
    if (n > 1) {
        throw new Error("boom " + n);
    }
    return n;
}
const table = {
    boom
};
function unrelated(name) {
    try {
        table.boom(2);
    } catch (e) {
        console.log(name, "caught", e.message);
    }
}
function textOr(x) {
    if (x > 10) {
        throw "big " + x;
    }
    return table.boom(x);
}
function text(x) {
    if (x === 5) {
        throw "small";
    }
    return textOr(x);
}
function digitsOr(x) {
    if (x > 10) {
        throw x + 0.5;
    }
    return table.boom(x);
}
function digits(x) {
    return digitsOr(x);
}
function levelOr(x) {
    if (x > 10) {
        throw x > 20 ? 5 : 1;
    }
    return table.boom(x);
}
function level(x) {
    return levelOr(x);
}
function namedOr(x) {
    if (x > 10) {
        throw "second";
    }
    return table.boom(x);
}
function named(x) {
    return namedOr(x);
}
function codedOr(x) {
    if (x > 10) {
        throw new Coded("c" + x);
    }
    return table.boom(x);
}
function coded(x) {
    return codedOr(x);
}
function eitherOr(x) {
    if (x > 20) {
        throw new RangeError("range");
    }
    if (x > 10) {
        throw "text";
    }
    return table.boom(x);
}
function either(x) {
    return eitherOr(x);
}
unrelated("before");
console.log(text(1), digits(1), level(1), named(1), coded(1), either(1));
try {
    text(5);
} catch (e) {
    console.log("string", e, e.length);
}
try {
    text(11);
} catch (e) {
    console.log("string", e, e.length);
}
try {
    digits(11);
} catch (e) {
    console.log("number", e + 1);
}
try {
    level(11);
} catch (e) {
    console.log("enum", e === 1);
}
try {
    level(21);
} catch (e) {
    console.log("enum", e === 5);
}
try {
    named(11);
} catch (e) {
    console.log("string enum", e === "second");
}
try {
    coded(11);
} catch (e) {
    console.log("generic class", e.code, e.message);
}
for (const x of [
    11,
    21
]){
    try {
        either(x);
    } catch (e) {
        console.log("union", typeof e === "string" ? e : e.message);
    }
}
unrelated("after");
