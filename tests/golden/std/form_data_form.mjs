// Node twin of form_data_form.velt: prints its .out.

export function email(form) {
    return String(new FormData(form).get("email"));
}
export function isNumber(el) {
    return el.type === "number";
}
export function text(el) {
    return `${el.type}:${el.value}`;
}
console.log(typeof email, typeof isNumber, typeof text);
class Login extends FormData {
    constructor(){
        super();
        this.set("user", "a");
    }
}
console.log(new Login().get("user"), new FormData(undefined).has("user"));
const make = ()=>new FormData();
console.log([
    ...make().keys()
].length);
