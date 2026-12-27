interface Act { act(): string }
class K { p = "k"; act(): string { return this.p } }
interface ActF { act: () => string }
const a: any = new K(); const b: any = { p: "o", act(): string { return "lit" } };
(b as ActF).act = () => "new"; console.log(b.act(), (b as Act).act());
(a as ActF).act = () => "own"; console.log(a.act(), (a as Act).act(), (a as K).act())
