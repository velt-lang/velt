async function tried(name, f) {
    try {
        console.log(name, String(await f()));
    } catch (e) {
        const kind = e instanceof RangeError ? "RangeError" : e instanceof TypeError ? "TypeError" : "other";
        console.log(name, kind, e.message);
    }
}
function passOn(status, body) {
    return new Response(body, {
        status,
        headers: {
            "x-from": "elsewhere"
        }
    });
}
const statuses = [
    "101",
    "199",
    "200",
    "200.9",
    "204",
    "205",
    "304",
    "599",
    "600",
    "0",
    "-1",
    "NaN",
    "65736"
];
for (const s of statuses){
    const status = Number(s);
    await tried(`text ${s}`, ()=>new Response("x", {
            status
        }).status);
    await tried(`empty text ${s}`, ()=>new Response("", {
            status
        }).status);
    await tried(`nothing ${s}`, ()=>new Response(null, {
            status
        }).status);
    await tried(`bytes ${s}`, ()=>new Response(new Uint8Array([
            1
        ]), {
            status
        }).status);
    await tried(`json ${s}`, ()=>Response.json({
            a: 1
        }, {
            status
        }).status);
    await tried(`passed on ${s}`, ()=>passOn(status, "x").headers.get("x-from"));
}
for (const s of [
    "200",
    "301",
    "302",
    "303",
    "304",
    "307",
    "308",
    "-1",
    "65838"
]){
    await tried(`redirect ${s}`, ()=>Response.redirect("http://a.test/", Number(s)).status);
}
const made = new Response("text", {
    status: 201,
    statusText: "Made",
    headers: {
        "X-A": "1"
    }
});
console.log(made.status, made.statusText, made.ok, made.headers.get("x-a"), made.headers.get("content-type"));
const typed = new Response("text", {
    headers: {
        "content-type": "text/html"
    }
});
console.log(typed.status, typed.headers.get("content-type"), await typed.text());
const data = Response.json([
    1
], {
    status: 202,
    headers: {
        "x-b": "2"
    }
});
console.log(data.status, data.headers.get("content-type"), data.headers.get("x-b"), await data.text());
const plain = new Response("text", {
    status: 203
});
plain.headers.append("x-c", "3");
console.log(plain.headers.get("content-type"), plain.headers.get("x-c"), await plain.text());
const to = Response.redirect("http://a.test/b");
console.log(to.status, to.headers.get("location"));
