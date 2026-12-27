// Node twin of tests/golden/lang/record_cast_copies_own_literal.velt.
function rename(u) {
    u.name = u.name.toUpperCase();
}
const mock = {
    name: "a",
    tags: {
        x: "1"
    }
};
const real = JSON.parse('{"name":"b","tags":{}}');
rename(real);
console.log(real.name, mock.tags.x);
