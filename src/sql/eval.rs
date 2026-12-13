use super::*;
use crate::{Row, Value, Value::*};
use SqlError::Execution;
use std::cmp::Ordering;

// The binder ensures non-null operands have the same type.
pub fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Null, Null) => Ordering::Equal,
        (Null, _) => Ordering::Less,
        (_, Null) => Ordering::Greater,
        (Int(x), Int(y)) => x.cmp(y),
        (String(x), String(y)) => x.cmp(y),
        (Bool(x), Bool(y)) => x.cmp(y),
        _ => unreachable!("comparison requires a common bound type"),
    }
}
fn checked(n: Option<i64>) -> SqlResult<Value> {
    n.map(Int)
        .ok_or_else(|| Execution("integer overflow".into()))
}
pub fn eval(e: &Scalar, row: &[Value], group: &[Row]) -> SqlResult<Value> {
    use Op::*;
    let get = |e| eval(e, row, group);
    match e {
        Expr::Literal(v) => Ok(v.clone()),
        Expr::Column(i) => row
            .get(*i)
            .cloned()
            .ok_or_else(|| Execution("unavailable column".into())),
        Expr::Unary(op, x) => match (op, get(x)?) {
            (IsNull, v) => Ok(Bool(v == Null)),
            (NotNull, v) => Ok(Bool(v != Null)),
            (_, Null) => Ok(Null),
            (Not, Bool(b)) => Ok(Bool(!b)),
            (Neg, Int(n)) => checked(n.checked_neg()),
            (Pos, Int(n)) => Ok(Int(n)),
            _ => Err(Execution("invalid unary operand".into())),
        },
        Expr::Binary(op, x, y) => {
            let (l, r) = (get(x)?, get(y)?);
            match op {
                And if l == Bool(false) || r == Bool(false) => Ok(Bool(false)),
                Or if l == Bool(true) || r == Bool(true) => Ok(Bool(true)),
                _ if l == Null || r == Null => Ok(Null),
                And => Ok(Bool(true)),
                Or => Ok(Bool(false)),
                Eq => Ok(Bool(l == r)),
                Ne => Ok(Bool(l != r)),
                Lt => Ok(Bool(compare(&l, &r).is_lt())),
                Le => Ok(Bool(compare(&l, &r).is_le())),
                Gt => Ok(Bool(compare(&l, &r).is_gt())),
                Ge => Ok(Bool(compare(&l, &r).is_ge())),
                _ => {
                    let (Int(a), Int(b)) = (l, r) else {
                        return Err(Execution("integer operands required".into()));
                    };
                    checked(match op {
                        Add => a.checked_add(b),
                        Sub => a.checked_sub(b),
                        Mul => a.checked_mul(b),
                        Div | Rem if b == 0 => return Err(Execution("division by zero".into())),
                        Div => a.checked_div(b),
                        Rem => a.checked_rem(b),
                        _ => return Err(Execution("unknown operator".into())),
                    })
                }
            }
        }
        Expr::Aggregate(f, arg) => aggregate(*f, arg.as_deref(), group),
    }
}
fn aggregate(f: Func, arg: Option<&Scalar>, group: &[Row]) -> SqlResult<Value> {
    let mut count = 0i64;
    let mut sum = 0i128;
    let mut best = Null;
    for row in group {
        let value = match arg {
            Some(x) => eval(x, row, &[])?,
            None => Int(1),
        };
        if value == Null {
            continue;
        }
        count += 1;
        match f {
            Func::Count => {}
            Func::Min | Func::Max => {
                if best == Null
                    || (if f == Func::Min {
                        compare(&value, &best).is_lt()
                    } else {
                        compare(&value, &best).is_gt()
                    })
                {
                    best = value;
                }
            }
            Func::Sum | Func::Avg => {
                if let Int(n) = value {
                    sum += i128::from(n);
                }
            }
        }
    }
    match f {
        Func::Count => Ok(Int(count)),
        _ if count == 0 => Ok(Null),
        Func::Sum => checked(sum.try_into().ok()),
        Func::Avg => {
            let (mut a, mut b) = (sum.abs(), i128::from(count));
            while b != 0 {
                (a, b) = (b, a % b);
            }
            Ok(String(format!("{}/{}", sum / a, i128::from(count) / a)))
        }
        _ => Ok(best),
    }
}
pub fn passes(e: Option<&Scalar>, row: &Row, group: &[Row]) -> SqlResult<bool> {
    match e {
        None => Ok(true),
        Some(e) => Ok(eval(e, row, group)? == Bool(true)),
    }
}
