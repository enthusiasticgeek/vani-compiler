//! Cheap, sound pre-pass for SMT proof obligations (2026-12-24).
//!
//! Most bounds/overflow obligations a large program generates are linear
//! facts over a few range-bounded integers: `0 <= i < 16  =>  i + 2 < 32`,
//! `0 <= k < 30  =>  k + 1 >= k`. Sending each one to z3 costs a query
//! (and on a cold cache, a solve). This module tries to discharge such an
//! obligation with linear forms plus interval bounds before z3 is asked.
//!
//! It only ever answers "proven" or "don't know". "Don't know" falls back
//! to z3, so it can make a verdict cheaper but never different -- with one
//! obligation: every "proven" must be true under the SMT encoding, which
//! uses fixed-width (wrapping) bit-vectors. So the pre-pass gives up
//! whenever any intermediate value could leave its type's range (where
//! the bit-vector result would wrap and stop matching integer arithmetic),
//! when a cast could change a value, and on anything it does not model.
//! `VANIC_INTERVAL_AUDIT=1` cross-checks every "proven" against z3.

use crate::ast::{BinaryOp, Expr, ExprKind, Type, UnaryOp};
use std::collections::BTreeMap;

/// Closed integer interval.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Iv {
    lo: i128,
    hi: i128,
}

impl Iv {
    fn point(v: i128) -> Self {
        Iv { lo: v, hi: v }
    }
    fn meet(self, o: Iv) -> Option<Iv> {
        let r = Iv { lo: self.lo.max(o.lo), hi: self.hi.min(o.hi) };
        if r.lo > r.hi { None } else { Some(r) }
    }
    fn within(self, o: Iv) -> bool {
        self.lo >= o.lo && self.hi <= o.hi
    }
}

fn type_range(ty: &Type) -> Option<Iv> {
    let bits = ty.bits()? as u32;
    if !ty.is_integer() || bits == 0 || bits > 64 {
        return None;
    }
    if ty.is_signed_integer() {
        Some(Iv { lo: -(1i128 << (bits - 1)), hi: (1i128 << (bits - 1)) - 1 })
    } else {
        Some(Iv { lo: 0, hi: (1i128 << bits) - 1 })
    }
}

const I64: Iv = Iv { lo: i64::MIN as i128, hi: i64::MAX as i128 };

/// A linear form `sum(coef * var) + c` whose value is known to stay inside
/// `range` at every intermediate step (so the bit-vector encoding computes
/// exactly this integer), plus the integer type it is computed in, if any
/// (bare literals have none and adapt to the other operand).
#[derive(Clone, Debug)]
struct Lin {
    terms: BTreeMap<String, i128>,
    c: i128,
    ty: Option<Type>,
}

struct Ctx<'a> {
    types: &'a BTreeMap<&'a str, &'a Type>,
    bounds: BTreeMap<String, Iv>,
}

impl<'a> Ctx<'a> {
    fn var_iv(&self, name: &str) -> Option<Iv> {
        let ty = self.types.get(name)?;
        let base = type_range(ty)?;
        match self.bounds.get(name) {
            Some(b) => base.meet(*b),
            None => Some(base),
        }
    }

    /// Interval of a linear form from its variables' intervals.
    fn eval(&self, l: &Lin) -> Option<Iv> {
        let mut lo = l.c;
        let mut hi = l.c;
        for (v, &k) in &l.terms {
            let iv = self.var_iv(v)?;
            let (a, b) = (k.checked_mul(iv.lo)?, k.checked_mul(iv.hi)?);
            lo = lo.checked_add(a.min(b))?;
            hi = hi.checked_add(a.max(b))?;
        }
        Some(Iv { lo, hi })
    }

    /// The range a value of `ty` may occupy without the encoding wrapping.
    fn limit(ty: &Option<Type>) -> Option<Iv> {
        match ty {
            Some(t) => type_range(t),
            None => Some(I64),
        }
    }

    fn checked(&self, l: Lin) -> Option<Lin> {
        let iv = self.eval(&l)?;
        if iv.within(Self::limit(&l.ty)?) { Some(l) } else { None }
    }

    fn lin(&self, e: &Expr) -> Option<Lin> {
        match &e.kind {
            ExprKind::Int(v) => {
                if !Iv::point(*v).within(I64) && !Iv::point(*v).within(Iv { lo: 0, hi: u64::MAX as i128 }) {
                    return None;
                }
                Some(Lin { terms: BTreeMap::new(), c: *v, ty: None })
            }
            ExprKind::Var(name) => {
                let ty = (*self.types.get(name.as_str())?).clone();
                type_range(&ty)?;
                let mut terms = BTreeMap::new();
                terms.insert(name.clone(), 1);
                Some(Lin { terms, c: 0, ty: Some(ty) })
            }
            ExprKind::Unary { op: UnaryOp::Neg, expr } => {
                let a = self.lin(expr)?;
                let r = Lin {
                    terms: a.terms.iter().map(|(k, v)| (k.clone(), -v)).collect(),
                    c: a.c.checked_neg()?,
                    ty: a.ty,
                };
                self.checked(r)
            }
            ExprKind::Binary { op, left, right } => {
                let a = self.lin(left)?;
                let b = self.lin(right)?;
                let ty = match (&a.ty, &b.ty) {
                    (Some(x), Some(y)) if x != y => return None,
                    (Some(x), _) | (_, Some(x)) => Some(x.clone()),
                    _ => None,
                };
                let r = match op {
                    BinaryOp::Add | BinaryOp::Sub => {
                        let s: i128 = if *op == BinaryOp::Add { 1 } else { -1 };
                        let mut terms = a.terms.clone();
                        for (k, v) in &b.terms {
                            *terms.entry(k.clone()).or_insert(0) += s * v;
                        }
                        terms.retain(|_, v| *v != 0);
                        Lin { terms, c: a.c.checked_add(s.checked_mul(b.c)?)?, ty }
                    }
                    BinaryOp::Mul => {
                        // Linear only when one side is a constant.
                        let (k, l) = if a.terms.is_empty() {
                            (a.c, b.clone())
                        } else if b.terms.is_empty() {
                            (b.c, a.clone())
                        } else {
                            return None;
                        };
                        let terms = l
                            .terms
                            .iter()
                            .map(|(n, v)| Some((n.clone(), v.checked_mul(k)?)))
                            .collect::<Option<BTreeMap<_, _>>>()?;
                        Lin { terms, c: l.c.checked_mul(k)?, ty }
                    }
                    _ => return None,
                };
                // Each operand must already be exact in the result type.
                let lim = Self::limit(&r.ty)?;
                if !self.eval(&a)?.within(lim) || !self.eval(&b)?.within(lim) {
                    return None;
                }
                self.checked(r)
            }
            ExprKind::Cast { expr, ty } => {
                // A cast preserves the value only when it already fits.
                let a = self.lin(expr)?;
                let tr = type_range(ty)?;
                if !self.eval(&a)?.within(tr) {
                    return None;
                }
                Some(Lin { ty: Some(ty.clone()), ..a })
            }
            ExprKind::Len { array } => {
                if let ExprKind::Var(name) = &array.kind {
                    let ty = self.types.get(name.as_str())?;
                    let inner = match ty {
                        Type::Ref(t) | Type::RefMut(t) => &**t,
                        t => *t,
                    };
                    if let Type::Array { length, .. } = inner {
                        let n = *length as i128;
                        return Some(Lin { terms: BTreeMap::new(), c: n, ty: Some(Type::U64) });
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// Is `l OP r` true for every value the variables can take?
    fn cmp_true(&self, op: BinaryOp, l: &Expr, r: &Expr) -> bool {
        let (Some(a), Some(b)) = (self.lin(l), self.lin(r)) else { return false };
        // Mixed signedness could compare reinterpreted bits: give up
        // unless both sides are provably non-negative.
        let signed = |t: &Option<Type>| t.as_ref().map(|t| t.is_signed_integer());
        if let (Some(x), Some(y)) = (signed(&a.ty), signed(&b.ty)) {
            if x != y {
                let (Some(ia), Some(ib)) = (self.eval(&a), self.eval(&b)) else { return false };
                if ia.lo < 0 || ib.lo < 0 {
                    return false;
                }
            }
        }
        let mut terms = a.terms.clone();
        for (k, v) in &b.terms {
            *terms.entry(k.clone()).or_insert(0) -= v;
        }
        terms.retain(|_, v| *v != 0);
        let Some(c) = a.c.checked_sub(b.c) else { return false };
        let d = Lin { terms, c, ty: None };
        let Some(iv) = self.eval(&d) else { return false };
        match op {
            BinaryOp::Lt => iv.hi < 0,
            BinaryOp::Le => iv.hi <= 0,
            BinaryOp::Gt => iv.lo > 0,
            BinaryOp::Ge => iv.lo >= 0,
            BinaryOp::Eq => iv.lo == 0 && iv.hi == 0,
            BinaryOp::Ne => iv.hi < 0 || iv.lo > 0,
            _ => false,
        }
    }

    fn holds(&self, goal: &Expr) -> bool {
        match &goal.kind {
            ExprKind::Bool(b) => *b,
            ExprKind::Binary { op: BinaryOp::And, left, right } => self.holds(left) && self.holds(right),
            ExprKind::Binary { op: BinaryOp::Or, left, right } => self.holds(left) || self.holds(right),
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::Eq | BinaryOp::Ne) =>
            {
                self.cmp_true(*op, left, right)
            }
            _ => false,
        }
    }

    /// Tighten variable bounds from a fact of the form `var OP const`
    /// (or `const OP var`), recursing through conjunctions.
    fn learn(&mut self, fact: &Expr) {
        match &fact.kind {
            ExprKind::Binary { op: BinaryOp::And, left, right } => {
                self.learn(left);
                self.learn(right);
            }
            ExprKind::Binary { op, left, right } => {
                let (name, k, op) = match (&left.kind, &right.kind) {
                    (ExprKind::Var(n), _) => match self.const_of(right) {
                        Some(k) => (n.clone(), k, *op),
                        None => return,
                    },
                    (_, ExprKind::Var(n)) => match self.const_of(left) {
                        Some(k) => (n.clone(), k, flip(*op)),
                        None => return,
                    },
                    _ => return,
                };
                // The encoding compares in the variable's own type: a
                // constant outside that range (e.g. `u < -1` on unsigned)
                // would be reinterpreted, so learn nothing from it.
                match self.types.get(name.as_str()).and_then(|t| type_range(t)) {
                    Some(tr) if Iv::point(k).within(tr) => {}
                    _ => return,
                }
                let iv = match op {
                    BinaryOp::Lt => Iv { lo: i128::MIN / 4, hi: k - 1 },
                    BinaryOp::Le => Iv { lo: i128::MIN / 4, hi: k },
                    BinaryOp::Gt => Iv { lo: k + 1, hi: i128::MAX / 4 },
                    BinaryOp::Ge => Iv { lo: k, hi: i128::MAX / 4 },
                    BinaryOp::Eq => Iv::point(k),
                    _ => return,
                };
                let cur = self.bounds.get(&name).copied().unwrap_or(Iv { lo: i128::MIN / 4, hi: i128::MAX / 4 });
                // An empty meet means the facts are contradictory; record
                // nothing rather than reason from a contradiction.
                if let Some(m) = cur.meet(iv) {
                    self.bounds.insert(name, m);
                }
            }
            _ => {}
        }
    }

    fn const_of(&self, e: &Expr) -> Option<i128> {
        let l = self.lin(e)?;
        if l.terms.is_empty() { Some(l.c) } else { None }
    }
}

fn flip(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::Lt => BinaryOp::Gt,
        BinaryOp::Le => BinaryOp::Ge,
        BinaryOp::Gt => BinaryOp::Lt,
        BinaryOp::Ge => BinaryOp::Le,
        o => o,
    }
}

/// `true` only if `goal` provably holds under `facts` (see module docs).
pub fn proves(goal: &Expr, facts: &[Expr], vars: &[(String, Type)]) -> bool {
    let types: BTreeMap<&str, &Type> = vars.iter().map(|(n, t)| (n.as_str(), t)).collect();
    let mut ctx = Ctx { types: &types, bounds: BTreeMap::new() };
    // Two rounds so a bound learned late can feed an earlier fact's
    // constant side (cheap; facts are few after relevance filtering).
    for _ in 0..2 {
        for f in facts {
            ctx.learn(f);
        }
    }
    ctx.holds(goal)
}
