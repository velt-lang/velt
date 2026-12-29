export class Far {
    static made = 12;
    static twice(xs) {
        return xs.length * 2;
    }
}
export function classOf(v) {
    return v.constructor;
}
export function isFar(v) {
    return v.constructor === Far;
}
