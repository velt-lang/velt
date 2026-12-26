// Node twin of literal_accessors_partial.velt.
function nested() {
    function merged(outer, inner) {
        return {
            get url () {
                return inner.url ?? outer.url;
            },
            set url (v){
                if (inner.url !== undefined) {
                    inner.url = v;
                } else {
                    outer.url = v ?? "";
                }
            },
            get status () {
                return inner.status ?? outer.status;
            },
            get locals () {
                return {
                    ...outer.locals,
                    ...inner.locals ?? {}
                };
            },
            get req () {
                return outer.req;
            }
        };
    }
    const log = [];
    const base = {
        url: "/base",
        status (c) {
            log.push(c);
        },
        locals: {
            a: 1
        },
        req: "R"
    };
    const m1 = merged(base, {
        locals: {
            b: 2
        }
    });
    const m2 = merged(base, m1);
    console.log(m1.url, m2.url, m2.req, JSON.stringify(m2.locals ?? {}));
    m2.url = "/new";
    console.log(base.url, m1.url, m2.url);
    m2.status?.(7);
    m1.status?.(8);
    console.log(log.join());
    console.log(Object.keys(m2).join(), JSON.stringify(m2));
}
function one() {
    let u = "/a";
    const codes = [];
    const outer = {
        url: "/o",
        status (c) {
            codes.push(c);
        },
        locals: {}
    };
    const m = {
        get url () {
            return u;
        },
        set url (v){
            u = v ?? "";
        },
        get status () {
            return outer.status;
        },
        locals: {}
    };
    console.log(m.url, Object.keys(m).join());
    m.url = "/b";
    console.log(u, m.url);
    m.status?.(404);
    console.log(codes.join(), "status" in m, "zz" in m);
}
function passed() {
    function member(e, self) {
        return look(self);
    }
    function look(c) {
        return c.url?.href ?? "none";
    }
    const o = {
        get url () {
            return new URL("http://x/" + (this.locals === undefined));
        },
        get request () {
            return {
                url: look(this)
            };
        },
        locals: undefined
    };
    console.log(o.request?.url, look(o));
    const seen = [];
    const p = {
        get status () {
            seen.push(this);
            return undefined;
        },
        locals: {}
    };
    p.status;
    console.log(seen.length, seen[0] === p, "status" in p, "url" in p);
    p["locals"] = {
        z: 1
    };
    console.log(JSON.stringify(p.locals ?? {}));
    p.locals = undefined;
    seen.length = 0;
    console.log(p.locals);
}
nested();
passed();
one();
