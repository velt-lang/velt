function main() {
    const n = null;
    const c = {
        app: null
    };
    const a = {
        name: "a",
        hello () {
            return "hi";
        }
    };
    console.log(n, c);
    console.log([
        n,
        n
    ], {
        a: {
            b: n
        }
    });
    console.log(new Set([
        n
    ]), new Map([
        [
            "k",
            n
        ]
    ]));
    console.log(`${n}`, [
        n,
        n
    ].join("|"), JSON.stringify([
        n,
        c
    ]));
    c.app = a;
    console.log(c.app.hello(), [
        n === null,
        c.app === a
    ]);
}
main();
