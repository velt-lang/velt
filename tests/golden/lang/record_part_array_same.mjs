// Node twin of record_part_array_same.velt.
const raw = JSON.parse('{"rows":[],"size":1}');
const table = raw;
const own = [
    {
        name: {
            text: "own"
        },
        id: 5
    }
];
console.log(own[0].name.text, table.rows.length);
raw.rows = [
    {
        name: {
            text: "a"
        },
        id: 1
    },
    {
        id: 2,
        name: {
            text: "b"
        }
    }
];
console.log(table.rows.length);
console.log(table.rows[0].name === raw.rows[0].name);
