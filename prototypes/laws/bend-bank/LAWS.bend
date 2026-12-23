import Base
import ./main.bend as Bank

law keeps_sum:
  for +n: Nat
  for +a: Nat
  for +b: Nat
  {Bank.total(Bank.transfer(n, a, b)) == Nat.add(a, b) : Nat}
