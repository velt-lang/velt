import Base
import ./main.bend as Bank
import ./LAWS.bend as Laws

def add_zero(+x: Nat) -> {Nat.add(x, 0n) == x : Nat}:
  match x:
    case 0n:
      {==}
    case 1n+p:
      %add_zero(p) : {1n+Nat.add(p, 0n) == 1n+_ : Nat}
      {==}

def add_succ(+x: Nat, +y: Nat) -> {Nat.add(x, 1n+y) == 1n+Nat.add(x, y) : Nat}:
  match x:
    case 0n:
      {==}
    case 1n+p:
      %add_succ(p, y) : {1n+Nat.add(p, 1n+y) == 1n+_ : Nat}
      {==}

# r + (n + b) == (n + r) + b
def swap(+n: Nat, +r: Nat, +b: Nat) -> {Nat.add(r, Nat.add(n, b)) == Nat.add(Nat.add(n, r), b) : Nat}:
  match n:
    case 0n:
      {==}
    case 1n+p:
      %swap(p, r, b) : {Nat.add(r, 1n+Nat.add(p, b)) == 1n+_ : Nat}
      add_succ(r, Nat.add(p, b))

# what take's answer means
def Ok(m: Maybe<&2, Nat>, n: Nat, a: Nat) -> Type:
  match m:
    case None{}:
      Unit
    case Some{r}:
      {Nat.add(n, r) == a : Nat}

def ok_succ(m: Maybe<&2, Nat>, -p: Nat, -q: Nat, o: Ok(m, p, q)) -> Ok(m, 1n+p, 1n+q):
  match m:
    case None{}:
      Unit{}
    case Some{r}:
      %o : {1n+Nat.add(p, r) == 1n+_ : Nat}
      {==}

def take_ok(+n: Nat, +a: Nat) -> Ok(Bank.take(n, a), n, a):
  match n a:
    case 0n a0:
      {==}
    case 1n+p 0n:
      Unit{}
    case 1n+p 1n+q:
      ok_succ(Bank.take(p, q), p, q, take_ok(p, q))

def settle_ok(m: Maybe<&2, Nat>, +n: Nat, +a: Nat, +b: Nat, o: Ok(m, n, a)) -> {Bank.total(Bank.settle(m, n, a, b)) == Nat.add(a, b) : Nat}:
  match m:
    case None{}:
      {==}
    case Some{+r}:
      %o : {Nat.add(r, Nat.add(n, b)) == Nat.add(_, b) : Nat}
      swap(n, r, b)

def Laws.keeps_sum(n, a, b):
  settle_ok(Bank.take(n, a), n, a, b, take_ok(n, a))
