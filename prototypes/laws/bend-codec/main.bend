import Base

type Expr is Data:
  Num{n: Nat}
  Add{l: Expr, r: Expr}
  Neg{e: Expr}

type Tok is Data:
  TNum{n: Nat}
  TAdd{}
  TNeg{}

# prefix form, in front of the text k
def print(e: Expr, k: List<&2, Tok>) -> List<&2, Tok>:
  match e:
    case Num{n}:
      TNum{n} <> k
    case Add{l, r}:
      print(r, print(l, TAdd{} <> k))
    case Neg{e}:
      print(e, TNeg{} <> k)

# postfix machine: None on underflow
def parse(ts: List<&2, Tok>, st: List<&2, Expr>) -> Maybe<&2, List<&2, Expr>>:
  match ts st:
    case Nil{} s:
      Some{s}
    case Con{TNum{n}, t} s:
      parse(t, Num{n} <> s)
    case Con{TAdd{}, t} Con{l, Con{r, s}}:
      parse(t, Add{l, r} <> s)
    case Con{TNeg{}, t} Con{e, s}:
      parse(t, Neg{e} <> s)
    case _ _:
      None{}
