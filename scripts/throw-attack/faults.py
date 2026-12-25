import re
import sys
b=sys.argv[1]+'/crates/velt_vir/src/lower/can_throw/'
def sub(f,a,c):
    s=open(b+f).read(); assert s.count(a)>=1,(f,a); open(b+f,'w').write(s.replace(a,c,1))
s=open(b+'mod.rs').read(); s+='\n/// A fault put in on purpose, for a check of the tests.\nfn fault(n: &str) -> bool {\n    std::env::var("FAULT").is_ok_and(|v| v == n)\n}\n'; open(b+'mod.rs','w').write(s)
# 1: a named function made a value isn't noted; 2: slots never throw; 3: first values of fields don't count; 4: what a generic throws by its callbacks is dropped; 5: two function types with another result type are never alike; 6: a finally's body doesn't count
sub('scan.rs','E::FnRef(d, targs) => self.made.push','E::FnRef(d, targs) if !super::fault("1") => self.made.push')
sub('ask.rs','self.can_throw().slots.contains(&(iface, slot))','!super::fault("2") && self.can_throw().slots.contains(&(iface, slot))')
sub('solve.rs','if !found.is_empty() {','if !found.is_empty() && !super::fault("3") {')
sub('solve.rs','if own && may_throw(self.types, t) && !by.contains(&t) {','if !super::fault("4") && own && may_throw(self.types, t) && !by.contains(&t) {')
sub('types.rs','&& self.ty(*r, *s, binds, depth + 1)','&& (!super::fault("5") || r == s) && self.ty(*r, *s, binds, depth + 1)')
sub('scan.rs','if let Some(b) = finally {','if let Some(b) = finally.as_ref().filter(|_| !super::fault("6")) {')
