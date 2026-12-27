// Node twin of json_value_as_generic.velt.
function read(s) {
    const v = JSON.parse(s);
    return v;
}
console.log(read('{"w":1,"h":2}').w);
