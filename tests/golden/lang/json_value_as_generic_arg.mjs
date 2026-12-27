// Node twin of json_value_as_generic_arg.velt.
function as(v) {
    return v;
}
console.log(as(JSON.parse('{"w":1,"h":2}')).w);
