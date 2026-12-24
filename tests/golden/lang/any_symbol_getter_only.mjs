const tag = Symbol("tag");
class Tagged {
    get [tag]() {
        return 1;
    }
}
function change(o) {
    try {
        o[tag] = 2;
        console.log("written", o[tag]);
    } catch (e) {
        console.log(e instanceof TypeError, e.message);
    }
}
change(new Tagged());
const record = {};
change(record);
