// Node twin of throws_limit_proxy_trap.velt.
function f0(g) {
    return f1(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f1(g) {
    return f2(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f2(g) {
    return f3(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f3(g) {
    return f4(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f4(g) {
    return f5(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f5(g) {
    return f6(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f6(g) {
    return f7(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f7(g) {
    return f8(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f8(g) {
    return f9(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f9(g) {
    return f10(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f10(g) {
    return f11(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f11(g) {
    return f12(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f12(g) {
    return f13(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f13(g) {
    return f14(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f14(g) {
    return f15(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f15(g) {
    return f16(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f16(g) {
    return f17(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f17(g) {
    return f18(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f18(g) {
    return f19(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f19(g) {
    return f20(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f20(g) {
    return f21(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f21(g) {
    return f22(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f22(g) {
    return f23(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f23(g) {
    return f24(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f24(g) {
    return f25(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f25(g) {
    return f26(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f26(g) {
    return f27(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f27(g) {
    return f28(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f28(g) {
    return f29(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f29(g) {
    return f30(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f30(g) {
    return f31(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f31(g) {
    return f32(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f32(g) {
    return f33(()=>{
        try {
            return g() + 1;
        } catch (e) {
            const x = e;
            throw x;
        }
    });
}
function f33(g) {
    return g();
}
const conf = new Proxy({
    port: 1,
    name: "n"
}, {
    get (t, k) {
        if (k === "name") {
            throw new RangeError("no name");
        }
        return t[k];
    }
});
try {
    console.log(f0(()=>conf.port));
} catch (e) {
    console.log("caught", e.message);
}
try {
    console.log(conf.name);
} catch (e) {
    console.log("caught", e.message);
}
const rd = (c)=>c.name.length;
function two(c) {
    return c.port + c.name.length;
}
try {
    two(conf);
} catch (e) {
    console.log("two", e.message);
}
try {
    rd(conf);
} catch (e) {
    console.log("rd", e.message);
}
