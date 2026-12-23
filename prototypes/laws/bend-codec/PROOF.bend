import Base
import ./main.bend as C
import ./LAWS.bend as Laws

def go(+e: C.Expr, +k: List<&2, C.Tok>, +s: List<&2, C.Expr>) -> {C.parse(C.print(e, k), s) == C.parse(k, e <> s) : Maybe<&2, List<&2, C.Expr>>}:
  match e:
    case C.Num{n}:
      {==}
    case C.Add{l, r}:
      %go(l, C.TAdd{} <> k, r <> s) : {C.parse(C.print(r, C.print(l, C.TAdd{} <> k)), s) == _ : Maybe<&2, List<&2, C.Expr>>}
      go(r, C.print(l, C.TAdd{} <> k), s)
    case C.Neg{x}:
      go(x, C.TNeg{} <> k, s)

def Laws.round_trip(e):
  go(e, [], [])
