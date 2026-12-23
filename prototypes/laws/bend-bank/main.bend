import Base

# a - n, or None when the account holds less than n
def take(n: Nat, a: Nat) -> Maybe<&2, Nat>:
  match n a:
    case 0n a0:
      Some{a0}
    case 1n+p 0n:
      None{}
    case 1n+p 1n+q:
      take(p, q)

def settle(m: Maybe<&2, Nat>, n: Nat, a: Nat, b: Nat) -> Nat & Nat:
  match m:
    case None{}:
      (a, b)
    case Some{r}:
      (r, Nat.add(n, b))

def transfer(+n: Nat, +a: Nat, b: Nat) -> Nat & Nat:
  settle(take(n, a), n, a, b)

def total(p: Nat & Nat) -> Nat:
  (a, b) = p
  Nat.add(a, b)

def main() -> Nat & Nat:
  transfer(30n, 100n, 5n)
