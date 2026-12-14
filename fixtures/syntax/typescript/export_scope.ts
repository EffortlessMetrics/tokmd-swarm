export function collect<T>(value: T) {
    function repeat(item: T) { return item; }
    const local = () => repeat(value);
    return local();
}
export const glyph = "λ", size = glyph.length;
export const bundle = { repeat() { return "object"; } };
export class First {
    label = "one";
    repeat() { const text = this.label; return text; }
    private hidden() { return 1; }
    protected helper = 2;
    #count = 0;
}
export default class Second { public repeat() { return "two"; } }
class Local { repeat() { return "local"; } }
