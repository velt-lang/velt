// Node twin of cast_field_named_as_method.velt: prints its .out.

class View {
    name = "view";
    t;
    render() {
        return "class";
    }
}
function load(s) {
    const v = JSON.parse(s);
    return v;
}
const a = load('{"name":"a"}');
a.render = ()=>"set";
console.log(a.name, a.render());
const held = new View();
console.log(held.name);
console.log(typeof new View().render);
class Failure extends Error {
    code = 1;
}
const failure = new Failure("n");
failure.extra = "y";
console.log(JSON.stringify(failure), JSON.stringify([
    failure,
    {
        failure
    }
]), Object.keys(failure));
