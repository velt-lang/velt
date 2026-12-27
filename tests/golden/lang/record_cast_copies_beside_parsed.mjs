// Node twin of tests/golden/lang/record_cast_copies_beside_parsed.velt.
const raw = {
    flags: {
        a: true
    },
    rows: [
        {
            id: 1,
            note: null
        }
    ]
};
const t = raw;
const mine = {
    id: 5,
    note: "o"
};
mine.note = "p";
const settings = JSON.parse('{"n":1}');
console.log(t.rows[0].id, t.flags.a, mine.note, settings.n);
