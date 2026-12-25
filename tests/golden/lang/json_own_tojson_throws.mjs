class Hold {
    toJSON = ()=>{
        throw new RangeError("field");
    };
}
const dynamic = {
    toJSON (key) {
        throw new RangeError("any " + key);
    }
};
const typed = {
    v: 1,
    toJSON () {
        throw new TypeError("typed");
    }
};
const record = {
    v: 1
};
record["toJSON"] = ()=>{
    throw new RangeError("record");
};
const fine = {
    toJSON: ()=>"fine"
};
try {
    console.log(JSON.stringify(dynamic));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify({
        a: [
            dynamic
        ]
    }));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify(typed));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify([
        typed
    ], null, 2));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify(record));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify(new Hold()));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify({
        x: dynamic,
        y: fine
    }, (k, v)=>v));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
try {
    console.log(JSON.stringify({
        y: fine
    }));
} catch (e) {
    console.log(e instanceof RangeError, String(e));
}
