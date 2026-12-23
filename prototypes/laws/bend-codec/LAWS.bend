import Base
import ./main.bend as C

law round_trip:
  for +e: C.Expr
  {C.parse(C.print(e, []), []) == Some{[e]} : Maybe<&2, List<&2, C.Expr>>}
