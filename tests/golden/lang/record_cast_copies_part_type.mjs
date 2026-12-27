// Node twin of tests/golden/lang/record_cast_copies_part_type.velt.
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
const outer = JSON.parse('{"name":"o","table":{"rows":[{"id":7,"note":"n"}],"flags":{"b":false}}}');
outer.table.rows[0].note = "p";
outer.table.flags = {
    c: true
};
console.log(t.rows[0].id, t.rows[0].note, t.flags.a, outer.table.rows[0].note, outer.table.flags.c, outer.name);
