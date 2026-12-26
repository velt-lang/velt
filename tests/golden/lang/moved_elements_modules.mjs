// Node twin of tests/golden/lang/moved_elements_modules.velt.
import * as shift from "./_moved_elements_shift.mjs";
import * as only from "./_moved_elements_look.mjs";
function both() {
    const q = [
        "a tested string",
        null
    ];
    if (q[0] !== null) {
        only.look(q);
        const v = q[0];
        console.log({
            v
        }, v.length);
        shift.look(q);
        const w = q[0];
        console.log({
            w
        });
    }
}
both();
