use vani::ast::Type;
use vani::backend::Backend;
use vani::backend_c::CBackend;
use vani::backend_llvm::LlvmBackend;
use vani::ir::{TypedExpr, TypedExprKind, TypedPrintItem, TypedProgram, TypedStmt};
use vani::ssa::lower_program;
use vani::ssa_backend_c;
use vani::ssa_backend_llvm;

/// Module-wide gate: returns false if any function uses a
/// feature the SSA backends don't yet cover safely. Avoids
/// emitting broken IR that would silently produce wrong
/// output (the runtime error would only surface in tests).
/// Per-backend `extra_reject` lets callers add backend-
/// specific exclusions on top of the common set (e.g.,
/// SSA-LLVM still rejects parallel-for and tasks; SSA-C
/// now handles parallel-for so it sets `false` here).
fn ssa_path_supports(
    ir: &TypedProgram,
    extra_reject: impl Fn(&TypedStmt) -> bool,
) -> bool {
    // `static` storage is emitted by the tree backends only (2026-12-01).
    if !ir.statics.is_empty() {
        return false;
    }
    // ... and so are ref_addr / addr_ref
    for f in &ir.functions {
        let body = format!("{:?}", f.body);
        if body.contains("name: \"ref_addr\"") || body.contains("name: \"addr_ref\"") || body.contains("name: \"addr_bytes\"") || body.contains("name: \"addr_slice\"") || body.contains("name: \"str_addr\"") || body.contains("name: \"addr_view\"") {
            return false;
        }
    }
    for f in &ir.functions {
        // BUG-44 (2026-07-30): neither SSA backend implements
        // `#[no_mangle]` bare-symbol emission (only the tree
        // backends' `NO_MANGLE_FN_REGISTRY`/`LLVM_NO_MANGLE_FN_
        // REGISTRY` populate-and-consult machinery does) — a
        // `#[no_mangle] fn` silently kept its normal `fn_<name>`
        // mangled symbol under the SSA fast path, breaking any
        // external C code (a linker script's reset vector, a
        // hand-written `extern` declaration) expecting the bare
        // name to resolve. Found auditing the build-systems
        // tutorial's own `#[no_mangle]` FFI-export example, which
        // failed identically on both backends. Reject the whole
        // module from the SSA path when ANY function is
        // `no_mangle`, so it falls back to the tree backend that
        // already gets this right, rather than reimplementing the
        // registry machinery in both SSA emitters.
        if f.no_mangle {
            return false;
        }
        for param in &f.params {
            if !ssa_type_supported(&param.ty) {
                return false;
            }
        }
        if !ssa_type_supported(&f.return_type) || matches!(f.return_type, Type::Array { .. }) {
            return false;
        }
        // BUG-116 (2026-08-05): `f.requires` is now lowered into a
        // real runtime guard at function entry (`ssa.rs`'s
        // `lower_function`) instead of being silently dropped —
        // but that lowering reuses `lower_expr_to_operand`, the
        // same expression lowerer the function BODY uses, which
        // doesn't know how to handle any construct
        // `expr_ssa_supported` would have rejected there (e.g. a
        // denylisted builtin like `sqrt` inside the clause).
        // Previously this was moot since nothing ever read
        // `f.requires` on this path at all; now an SSA-unsupported
        // `requires` clause must reject the whole module the same
        // way an SSA-unsupported body expression already does, so
        // it falls back to the tree backend (which has always
        // handled arbitrary `requires` expressions) instead of
        // emitting invalid IR (confirmed: a bare `sqrt(x)` inside
        // `requires` with no `sqrt` call in the body previously
        // produced a reference to a nonexistent `@fn_sqrt`).
        for req in &f.requires {
            if !expr_ssa_supported(req) {
                return false;
            }
        }
        if !stmts_ssa_supported(&f.body, &extra_reject) {
            return false;
        }
    }
    true
}

/// SSA-LLVM handles `parallel for` (full reduction op
/// table) and `task`/`join` (single-block bodies via
/// pthread_create/CreateThread outlining). Multi-block
/// task bodies and other unsupported shapes surface
/// `EmitError` from inside the SSA-LLVM emit → tree-LLVM
/// fallback.
fn ssa_llvm_extra_reject(stmt: &TypedStmt) -> bool {
    // Closure #212: `Vec<Atomic<T>>` / `Vec<Channel<T,N>>`
    // route through SSA-LLVM's vec literal emit which
    // expects the element to be a value-shaped LLVM type
    // (i32, i64, struct, …). SSA-LLVM represents Atomic
    // as the alloca *pointer* (so subsequent `&counter`
    // references reuse the same address), and Channel
    // similarly indirects through the struct. Storing a
    // pointer-shaped SSA value into an `i32` Vec slot
    // emits `store i32 %ptr, …` which fails the LLVM IR
    // verifier with a type mismatch. Tree-LLVM doesn't
    // have this issue (it goes through a different vec
    // emit path) — gate Vec<Atomic|Channel> out of SSA-
    // LLVM so it falls back to tree-LLVM. Also gates any
    // outer Vec containing Atomic/Channel at any nesting
    // depth.
    stmt_uses_vec_of_atomic_or_channel(stmt)
        || stmt_calls_f64_to_str_fixed(stmt)
        || stmt_calls_file_line_read(stmt)
}

/// `f64_to_str_fixed(x, decimals)` (fixed-decimal-place float
/// formatting) has no implementation in either SSA backend's
/// builtin dispatch. Both SSA backends' `TypedExprKind::Call`
/// lowering silently falls back to "assume this is a
/// user-defined function" for any name it doesn't recognize —
/// there's no error to catch, so `ssa_path_supports` can't
/// detect the gap on its own. Gate it out explicitly so
/// programs using it fall back to the tree backends, which do
/// implement it (`intent_f64_to_str_fixed` in both
/// `backend_c.rs` and `backend_llvm.rs`).
fn stmt_calls_f64_to_str_fixed(stmt: &TypedStmt) -> bool {
    match stmt {
        TypedStmt::Let { expr, .. } | TypedStmt::Reassign { expr, .. } => {
            expr_calls_f64_to_str_fixed(expr)
        }
        TypedStmt::Discard { expr }
        | TypedStmt::Return { expr }
        | TypedStmt::Assert { expr, .. }
        | TypedStmt::Prove { expr } => expr_calls_f64_to_str_fixed(expr),
        TypedStmt::Print { items } => items.iter().any(|i| match i {
            TypedPrintItem::Expr(e, _) => expr_calls_f64_to_str_fixed(e),
            TypedPrintItem::Str(_, _) => false,
        }),
        TypedStmt::If { cond, then_body, else_body } => {
            expr_calls_f64_to_str_fixed(cond)
                || then_body.iter().any(stmt_calls_f64_to_str_fixed)
                || else_body.iter().any(stmt_calls_f64_to_str_fixed)
        }
        TypedStmt::While { cond, body, .. } => {
            expr_calls_f64_to_str_fixed(cond)
                || body.iter().any(stmt_calls_f64_to_str_fixed)
        }
        TypedStmt::For { start, end, body, .. } => {
            expr_calls_f64_to_str_fixed(start)
                || expr_calls_f64_to_str_fixed(end)
                || body.iter().any(stmt_calls_f64_to_str_fixed)
        }
        TypedStmt::ForIter { body, .. } => {
            body.iter().any(stmt_calls_f64_to_str_fixed)
        }
        TypedStmt::IndexAssign { index, value, .. } => {
            expr_calls_f64_to_str_fixed(index) || expr_calls_f64_to_str_fixed(value)
        }
        TypedStmt::FieldAssign { object, value, .. } => {
            expr_calls_f64_to_str_fixed(object) || expr_calls_f64_to_str_fixed(value)
        }
        TypedStmt::TaskSpawn { body, .. } => {
            body.iter().any(stmt_calls_f64_to_str_fixed)
        }
        _ => false,
    }
}

fn expr_calls_f64_to_str_fixed(expr: &TypedExpr) -> bool {
    use vani::ir::TypedExprKind as E;
    if let E::Call { name, args, .. } = &expr.kind {
        if name == "f64_to_str_fixed" {
            return true;
        }
        return args.iter().any(expr_calls_f64_to_str_fixed);
    }
    match &expr.kind {
        E::Unary { expr, .. } | E::Cast { expr, .. } | E::Len { array: expr, .. } => {
            expr_calls_f64_to_str_fixed(expr)
        }
        E::Binary { left, right, .. } => {
            expr_calls_f64_to_str_fixed(left) || expr_calls_f64_to_str_fixed(right)
        }
        E::ArrayLit { elements } => elements.iter().any(expr_calls_f64_to_str_fixed),
        E::CallIndirect { callee, args } => {
            expr_calls_f64_to_str_fixed(callee)
                || args.iter().any(expr_calls_f64_to_str_fixed)
        }
        E::Index { array, index, .. } => {
            expr_calls_f64_to_str_fixed(array) || expr_calls_f64_to_str_fixed(index)
        }
        E::Tuple { elements } => elements.iter().any(expr_calls_f64_to_str_fixed),
        E::TupleAccess { tuple, .. } => expr_calls_f64_to_str_fixed(tuple),
        E::StructLit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_calls_f64_to_str_fixed(e))
        }
        E::FieldAccess { object, .. } => expr_calls_f64_to_str_fixed(object),
        E::EnumVariantWithPayload { payload, .. } => expr_calls_f64_to_str_fixed(payload),
        E::IfExpr { cond, then_value, else_value } => {
            expr_calls_f64_to_str_fixed(cond)
                || expr_calls_f64_to_str_fixed(then_value)
                || expr_calls_f64_to_str_fixed(else_value)
        }
        E::Match { scrutinee, arms } => {
            expr_calls_f64_to_str_fixed(scrutinee)
                || arms.iter().any(|arm| expr_calls_f64_to_str_fixed(&arm.body))
        }
        E::Block { stmts, tail } => {
            stmts.iter().any(stmt_calls_f64_to_str_fixed)
                || expr_calls_f64_to_str_fixed(tail)
        }
        _ => false,
    }
}

/// BUG-1 (found publishing vani-bignum's downstream work,
/// 2026-07-24): `file_read_line`/`stdin_read_line` have no
/// implementation in the SSA-LLVM backend's builtin dispatch
/// either — same silent "assume this is a user-defined function"
/// fallback as `f64_to_str_fixed` (see `stmt_calls_f64_to_str_fixed`
/// above), which mangles the call to `@fn_file_read_line` /
/// `@fn_stdin_read_line` and fails at link time instead of at
/// compile time. Gate these out so programs using them fall back to
/// the tree-LLVM backend, which now implements them directly
/// (`@intent_file_read_line`/`@intent_stdin_read_line`, see
/// `backend_llvm.rs`'s preamble emission).
fn stmt_calls_file_line_read(stmt: &TypedStmt) -> bool {
    match stmt {
        TypedStmt::Let { expr, .. } | TypedStmt::Reassign { expr, .. } => {
            expr_calls_file_line_read(expr)
        }
        TypedStmt::Discard { expr }
        | TypedStmt::Return { expr }
        | TypedStmt::Assert { expr, .. }
        | TypedStmt::Prove { expr } => expr_calls_file_line_read(expr),
        TypedStmt::Print { items } => items.iter().any(|i| match i {
            TypedPrintItem::Expr(e, _) => expr_calls_file_line_read(e),
            TypedPrintItem::Str(_, _) => false,
        }),
        TypedStmt::If { cond, then_body, else_body } => {
            expr_calls_file_line_read(cond)
                || then_body.iter().any(stmt_calls_file_line_read)
                || else_body.iter().any(stmt_calls_file_line_read)
        }
        TypedStmt::While { cond, body, .. } => {
            expr_calls_file_line_read(cond)
                || body.iter().any(stmt_calls_file_line_read)
        }
        TypedStmt::For { start, end, body, .. } => {
            expr_calls_file_line_read(start)
                || expr_calls_file_line_read(end)
                || body.iter().any(stmt_calls_file_line_read)
        }
        TypedStmt::ForIter { body, .. } => {
            body.iter().any(stmt_calls_file_line_read)
        }
        TypedStmt::IndexAssign { index, value, .. } => {
            expr_calls_file_line_read(index) || expr_calls_file_line_read(value)
        }
        TypedStmt::FieldAssign { object, value, .. } => {
            expr_calls_file_line_read(object) || expr_calls_file_line_read(value)
        }
        TypedStmt::TaskSpawn { body, .. } => {
            body.iter().any(stmt_calls_file_line_read)
        }
        _ => false,
    }
}

fn expr_calls_file_line_read(expr: &TypedExpr) -> bool {
    use vani::ir::TypedExprKind as E;
    if let E::Call { name, args, .. } = &expr.kind {
        if name == "file_read_line" || name == "stdin_read_line" {
            return true;
        }
        return args.iter().any(expr_calls_file_line_read);
    }
    match &expr.kind {
        E::Unary { expr, .. } | E::Cast { expr, .. } | E::Len { array: expr, .. } => {
            expr_calls_file_line_read(expr)
        }
        E::Binary { left, right, .. } => {
            expr_calls_file_line_read(left) || expr_calls_file_line_read(right)
        }
        E::ArrayLit { elements } => elements.iter().any(expr_calls_file_line_read),
        E::CallIndirect { callee, args } => {
            expr_calls_file_line_read(callee)
                || args.iter().any(expr_calls_file_line_read)
        }
        E::Index { array, index, .. } => {
            expr_calls_file_line_read(array) || expr_calls_file_line_read(index)
        }
        E::Tuple { elements } => elements.iter().any(expr_calls_file_line_read),
        E::TupleAccess { tuple, .. } => expr_calls_file_line_read(tuple),
        E::StructLit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_calls_file_line_read(e))
        }
        E::FieldAccess { object, .. } => expr_calls_file_line_read(object),
        E::EnumVariantWithPayload { payload, .. } => expr_calls_file_line_read(payload),
        E::IfExpr { cond, then_value, else_value } => {
            expr_calls_file_line_read(cond)
                || expr_calls_file_line_read(then_value)
                || expr_calls_file_line_read(else_value)
        }
        E::Match { scrutinee, arms } => {
            expr_calls_file_line_read(scrutinee)
                || arms.iter().any(|arm| expr_calls_file_line_read(&arm.body))
        }
        E::Block { stmts, tail } => {
            stmts.iter().any(stmt_calls_file_line_read)
                || expr_calls_file_line_read(tail)
        }
        _ => false,
    }
}

/// BUG found auditing 05_simd.md (2026-08-01): SSA-C never
/// implemented `vec_with_capacity` (SSA-LLVM did) -- the checker
/// accepts it cleanly, but SSA-C's builtin dispatch falls through
/// to an ordinary (nonexistent) function call, failing a real `cc`
/// compile with "implicit declaration of function". Mirrors
/// `stmt_calls_file_line_read`/`expr_calls_file_line_read` exactly.
fn stmt_calls_vec_with_capacity(stmt: &TypedStmt) -> bool {
    match stmt {
        TypedStmt::Let { expr, .. } | TypedStmt::Reassign { expr, .. } => {
            expr_calls_vec_with_capacity(expr)
        }
        TypedStmt::Discard { expr }
        | TypedStmt::Return { expr }
        | TypedStmt::Assert { expr, .. }
        | TypedStmt::Prove { expr } => expr_calls_vec_with_capacity(expr),
        TypedStmt::Print { items } => items.iter().any(|i| match i {
            TypedPrintItem::Expr(e, _) => expr_calls_vec_with_capacity(e),
            TypedPrintItem::Str(_, _) => false,
        }),
        TypedStmt::If { cond, then_body, else_body } => {
            expr_calls_vec_with_capacity(cond)
                || then_body.iter().any(stmt_calls_vec_with_capacity)
                || else_body.iter().any(stmt_calls_vec_with_capacity)
        }
        TypedStmt::While { cond, body, .. } => {
            expr_calls_vec_with_capacity(cond)
                || body.iter().any(stmt_calls_vec_with_capacity)
        }
        TypedStmt::For { start, end, body, .. } => {
            expr_calls_vec_with_capacity(start)
                || expr_calls_vec_with_capacity(end)
                || body.iter().any(stmt_calls_vec_with_capacity)
        }
        TypedStmt::ForIter { body, .. } => {
            body.iter().any(stmt_calls_vec_with_capacity)
        }
        TypedStmt::IndexAssign { index, value, .. } => {
            expr_calls_vec_with_capacity(index) || expr_calls_vec_with_capacity(value)
        }
        TypedStmt::FieldAssign { object, value, .. } => {
            expr_calls_vec_with_capacity(object) || expr_calls_vec_with_capacity(value)
        }
        TypedStmt::TaskSpawn { body, .. } => {
            body.iter().any(stmt_calls_vec_with_capacity)
        }
        _ => false,
    }
}

fn expr_calls_vec_with_capacity(expr: &TypedExpr) -> bool {
    use vani::ir::TypedExprKind as E;
    if let E::Call { name, args, .. } = &expr.kind {
        if name == "vec_with_capacity" {
            return true;
        }
        return args.iter().any(expr_calls_vec_with_capacity);
    }
    match &expr.kind {
        E::Unary { expr, .. } | E::Cast { expr, .. } | E::Len { array: expr, .. } => {
            expr_calls_vec_with_capacity(expr)
        }
        E::Binary { left, right, .. } => {
            expr_calls_vec_with_capacity(left) || expr_calls_vec_with_capacity(right)
        }
        E::ArrayLit { elements } => elements.iter().any(expr_calls_vec_with_capacity),
        E::CallIndirect { callee, args } => {
            expr_calls_vec_with_capacity(callee)
                || args.iter().any(expr_calls_vec_with_capacity)
        }
        E::Index { array, index, .. } => {
            expr_calls_vec_with_capacity(array) || expr_calls_vec_with_capacity(index)
        }
        E::Tuple { elements } => elements.iter().any(expr_calls_vec_with_capacity),
        E::TupleAccess { tuple, .. } => expr_calls_vec_with_capacity(tuple),
        E::StructLit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_calls_vec_with_capacity(e))
        }
        E::FieldAccess { object, .. } => expr_calls_vec_with_capacity(object),
        E::EnumVariantWithPayload { payload, .. } => expr_calls_vec_with_capacity(payload),
        E::IfExpr { cond, then_value, else_value } => {
            expr_calls_vec_with_capacity(cond)
                || expr_calls_vec_with_capacity(then_value)
                || expr_calls_vec_with_capacity(else_value)
        }
        E::Match { scrutinee, arms } => {
            expr_calls_vec_with_capacity(scrutinee)
                || arms.iter().any(|arm| expr_calls_vec_with_capacity(&arm.body))
        }
        E::Block { stmts, tail } => {
            stmts.iter().any(stmt_calls_vec_with_capacity)
                || expr_calls_vec_with_capacity(tail)
        }
        _ => false,
    }
}

fn ty_contains_vec_of_atomic_or_channel(ty: &Type) -> bool {
    match ty {
        Type::Vec(inner) => matches!(
            &**inner,
            // BUG-218: `Vec<Mutex<T>>`/`Vec<Guard<T>>`/
            // `Vec<RwLock<T>>`/`Vec<ReadGuard<T>>`/
            // `Vec<WriteGuard<T>>` fail to link on LLVM for ANY T,
            // including `i64` (unlike the bare-type gate in
            // `ty_contains_non_i64_mutex_family`, which only
            // rejects non-i64 T) -- confirmed via a direct
            // `Vec<Mutex<i64>>` repro: `opt`/`llc` reject
            // "base element of getelementptr must be sized" for
            // `%intent_mutex_int64_t`. Root cause: a program mixing
            // `Vec<Mutex<T>>` with otherwise-SSA-eligible code
            // reuses tree-LLVM's generic Vec-bundle machinery
            // (`vec_element_size_expr`/`llvm_mutex_struct`, which
            // references the per-element-type name from BUG-19),
            // while `ssa_backend_llvm.rs`'s OWN Mutex/Guard
            // declaration (used for any non-Vec Mutex ops in the
            // SAME function) hardcodes the OLDER, disconnected name
            // -- a cross-file/cross-representation type-name
            // mismatch, same failure family as Atomic/Channel just
            // below but triggered by naming rather than pointer-vs-
            // value shape. C doesn't have this problem (confirmed
            // clean via the same repro on `--backend=c`) so this
            // stays LLVM-only, mirroring Atomic/Channel's own scope.
            Type::Atomic(_) | Type::Channel(_, _) | Type::Mutex(_) | Type::Guard(_)
                | Type::RwLock(_) | Type::ReadGuard(_) | Type::WriteGuard(_)
        ) || ty_contains_vec_of_atomic_or_channel(inner),
        Type::Array { element, .. } => ty_contains_vec_of_atomic_or_channel(element),
        Type::Ref(inner) | Type::RefMut(inner) => {
            ty_contains_vec_of_atomic_or_channel(inner)
        }
        Type::Tuple(elements) => elements
            .iter()
            .any(ty_contains_vec_of_atomic_or_channel),
        Type::FnPtr(params, ret) => {
            params.iter().any(ty_contains_vec_of_atomic_or_channel)
                || ty_contains_vec_of_atomic_or_channel(ret)
        }
        _ => false,
    }
}

fn expr_uses_vec_of_atomic_or_channel(expr: &vani::ir::TypedExpr) -> bool {
    if ty_contains_vec_of_atomic_or_channel(&expr.ty) {
        return true;
    }
    use vani::ir::TypedExprKind as E;
    match &expr.kind {
        E::Unary { expr, .. } | E::Cast { expr, .. } | E::Len { array: expr, .. } => {
            expr_uses_vec_of_atomic_or_channel(expr)
        }
        E::Binary { left, right, .. } => {
            expr_uses_vec_of_atomic_or_channel(left)
                || expr_uses_vec_of_atomic_or_channel(right)
        }
        E::Call { args, .. }
        | E::ArrayLit { elements: args } => {
            args.iter().any(expr_uses_vec_of_atomic_or_channel)
        }
        E::CallIndirect { callee, args } => {
            expr_uses_vec_of_atomic_or_channel(callee)
                || args.iter().any(expr_uses_vec_of_atomic_or_channel)
        }
        E::Index { array, index, .. } => {
            expr_uses_vec_of_atomic_or_channel(array)
                || expr_uses_vec_of_atomic_or_channel(index)
        }
        E::Tuple { elements } => {
            elements.iter().any(expr_uses_vec_of_atomic_or_channel)
        }
        E::TupleAccess { tuple, .. } => expr_uses_vec_of_atomic_or_channel(tuple),
        E::StructLit { fields, .. } => fields
            .iter()
            .any(|(_, e)| expr_uses_vec_of_atomic_or_channel(e)),
        E::FieldAccess { object, .. } => expr_uses_vec_of_atomic_or_channel(object),
        E::EnumVariantWithPayload { payload, .. } => {
            expr_uses_vec_of_atomic_or_channel(payload)
        }
        E::IfExpr { cond, then_value, else_value } => {
            expr_uses_vec_of_atomic_or_channel(cond)
                || expr_uses_vec_of_atomic_or_channel(then_value)
                || expr_uses_vec_of_atomic_or_channel(else_value)
        }
        E::Match { scrutinee, arms } => {
            expr_uses_vec_of_atomic_or_channel(scrutinee)
                || arms.iter().any(|arm| expr_uses_vec_of_atomic_or_channel(&arm.body))
        }
        E::Block { stmts, tail } => {
            stmts.iter().any(stmt_uses_vec_of_atomic_or_channel)
                || expr_uses_vec_of_atomic_or_channel(tail)
        }
        _ => false,
    }
}

fn stmt_uses_vec_of_atomic_or_channel(stmt: &TypedStmt) -> bool {
    match stmt {
        TypedStmt::Let { ty, expr, .. } | TypedStmt::Reassign { ty, expr, .. } => {
            ty_contains_vec_of_atomic_or_channel(ty)
                || expr_uses_vec_of_atomic_or_channel(expr)
        }
        TypedStmt::Drop { ty, .. } => ty_contains_vec_of_atomic_or_channel(ty),
        TypedStmt::Discard { expr }
        | TypedStmt::Return { expr }
        | TypedStmt::Assert { expr, .. }
        | TypedStmt::Prove { expr } => expr_uses_vec_of_atomic_or_channel(expr),
        TypedStmt::Print { items } => items.iter().any(|i| match i {
            TypedPrintItem::Expr(e, _) => expr_uses_vec_of_atomic_or_channel(e),
            TypedPrintItem::Str(_, _) => false,
        }),
        TypedStmt::If { cond, then_body, else_body } => {
            expr_uses_vec_of_atomic_or_channel(cond)
                || then_body.iter().any(stmt_uses_vec_of_atomic_or_channel)
                || else_body.iter().any(stmt_uses_vec_of_atomic_or_channel)
        }
        TypedStmt::While { cond, body, .. } => {
            expr_uses_vec_of_atomic_or_channel(cond)
                || body.iter().any(stmt_uses_vec_of_atomic_or_channel)
        }
        TypedStmt::For { start, end, body, .. } => {
            expr_uses_vec_of_atomic_or_channel(start)
                || expr_uses_vec_of_atomic_or_channel(end)
                || body.iter().any(stmt_uses_vec_of_atomic_or_channel)
        }
        TypedStmt::ForIter { body, element_ty, collection_ty, .. } => {
            ty_contains_vec_of_atomic_or_channel(element_ty)
                || ty_contains_vec_of_atomic_or_channel(collection_ty)
                || body.iter().any(stmt_uses_vec_of_atomic_or_channel)
        }
        TypedStmt::IndexAssign { index, value, .. } => {
            expr_uses_vec_of_atomic_or_channel(index)
                || expr_uses_vec_of_atomic_or_channel(value)
        }
        TypedStmt::FieldAssign { object, value, .. } => {
            expr_uses_vec_of_atomic_or_channel(object)
                || expr_uses_vec_of_atomic_or_channel(value)
        }
        TypedStmt::TaskSpawn { body, .. } => {
            body.iter().any(stmt_uses_vec_of_atomic_or_channel)
        }
        _ => false,
    }
}

/// SSA-C now handles both `parallel for` (via OpenMP
/// pragmas + reduction clauses) and `task`/`join` (via the
/// `intent_thread_create`/`intent_thread_join` runtime
/// wrappers + outlined `static void* intent_task_<N>(void*)`
/// helpers). Multi-block task bodies and non-canonical
/// parallel-for carry shapes still surface `EmitError` →
/// tree-C fallback.
fn ssa_c_extra_reject(stmt: &TypedStmt) -> bool {
    // Same gap as SSA-LLVM (see `ssa_llvm_extra_reject` /
    // `stmt_calls_file_line_read`) -- SSA-C's builtin dispatch
    // doesn't implement `file_read_line`/`stdin_read_line` either,
    // so it silently mangles the call to a user-fn symbol instead
    // of erroring. Fall back to tree-C, which has always implemented
    // these correctly.
    stmt_calls_f64_to_str_fixed(stmt) || stmt_calls_file_line_read(stmt)
        // Found auditing tutorials/src/advanced/05_simd.md
        // (2026-08-01): `vec_with_capacity` is implemented in
        // SSA-LLVM (`ssa_backend_llvm.rs`) but was never ported to
        // SSA-C -- unlike `vec_fill` (already in the shared
        // `expr_ssa_supported` reject list above, since it's
        // missing from BOTH SSA backends), `vec_with_capacity`
        // genuinely works on SSA-LLVM, so rejecting it in the
        // *shared* list would needlessly lose LLVM's SSA fast path
        // too. Reject only on the C side here instead, matching
        // this function's existing per-backend-gap pattern.
        || stmt_calls_vec_with_capacity(stmt)
}

/// BUG-218: `Mutex<T>`/`Guard<T>`/`RwLock<T>`/`ReadGuard<T>`/
/// `WriteGuard<T>` for any T OTHER than `i64` are silently broken on
/// both SSA backends -- confirmed via a direct repro, a plain (no
/// Vec involved) `Mutex<i32>` fails LLVM IR verification
/// (`'%v_0' defined with type 'i32' but expected 'i64'`) and fails
/// to compile on the C side (`implicit declaration of function
/// 'intent_mutex_int32_t_new'`). Root cause: `ssa_backend_llvm.rs`
/// and `ssa_backend_c.rs` each unconditionally emit ONLY the
/// hardcoded i64 Mutex/Guard bundle (`emit_intent_mutex_helpers_c`,
/// literally named "Legacy: emit full i64 mutex helpers") --
/// neither SSA backend was ever updated to the per-element-type
/// generic bundle emission tree-C/tree-LLVM got in BUG-19
/// (2026-07-27), which loops over every DISTINCT element type the
/// program actually uses (`collect_mutex_specs`/
/// `collect_rwlock_specs`). The checker happily accepts `Mutex<i32>`
/// (nothing stops it type-checking), so this reaches codegen and
/// breaks. Rather than duplicate tree's generic per-T bundle
/// emission into both SSA backends (a substantially larger, riskier
/// change touching `Module`-level codegen in two files that don't
/// currently have access to the original `TypedProgram` to scan),
/// gate the whole module out of the SSA fast path whenever a non-
/// i64 element appears anywhere in this type -- the tree backends
/// already handle arbitrary T correctly and unconditionally.
fn ty_contains_non_i64_mutex_family(ty: &Type) -> bool {
    match ty {
        Type::Mutex(inner)
        | Type::Guard(inner)
        | Type::RwLock(inner)
        | Type::ReadGuard(inner)
        | Type::WriteGuard(inner) => {
            !matches!(**inner, Type::I64) || ty_contains_non_i64_mutex_family(inner)
        }
        Type::Vec(inner) | Type::Atomic(inner) | Type::Box(inner) => {
            ty_contains_non_i64_mutex_family(inner)
        }
        Type::Array { element, .. } => ty_contains_non_i64_mutex_family(element),
        Type::Ref(inner) | Type::RefMut(inner) => ty_contains_non_i64_mutex_family(inner),
        Type::Tuple(elements) => elements.iter().any(ty_contains_non_i64_mutex_family),
        Type::FnPtr(params, ret) => {
            params.iter().any(ty_contains_non_i64_mutex_family)
                || ty_contains_non_i64_mutex_family(ret)
        }
        _ => false,
    }
}

fn ssa_type_supported(ty: &Type) -> bool {
    // Every concurrency primitive now flows through SSA
    // (Atomic + Mutex/Guard + Channel) on both SSA-C and
    // SSA-LLVM. Anything an SSA backend can't yet handle
    // surfaces `EmitError` from inside its emit and falls
    // back per-backend in `emit_c_via_ssa` /
    // `emit_llvm_via_ssa`.
    //
    // Exception (closure #239): `[T; N]` in return position
    // routes through tree-LLVM. SSA-LLVM's array-return emit
    // returns a pointer to a stack-alloca'd array (the
    // pointer dangles after the fn returns); tree-C's
    // struct-wrap also lives in tree-side emit. Fix by
    // gating away from SSA when an array return appears
    // anywhere in the program.
    // 2026-12-25: tried lowering array locals/params through SSA; reverted
    // the same day -- SSA treats an array value as its alloca pointer, so
    // `let b = a;` and passing an array by value aliased the source
    // (writes through the copy changed the original). Arrays stay on the
    // tree backends until SSA copies them.
    if matches!(ty, Type::Array { .. }) {
        return false;
    }
    // Slices (`ref [T]`): SSA-lowered since 2026-12-25 for scalar
    // elements behind a reference; a slice nested in another type
    // (array of slices, Vec of slices, ...) stays on the tree backends.
    if format!("{:?}", ty).contains("Slice(")
        && !matches!(ty, Type::Ref(t) | Type::RefMut(t) if matches!(**t, Type::Slice(_)))
    {
        return false;
    }
    // BUG-218: see `ty_contains_non_i64_mutex_family`'s own doc
    // comment above.
    if ty_contains_non_i64_mutex_family(ty) {
        return false;
    }
    true
}

fn stmts_ssa_supported(stmts: &[TypedStmt], extra_reject: &impl Fn(&TypedStmt) -> bool) -> bool {
    stmts.iter().all(|s| stmt_ssa_supported(s, extra_reject))
}

fn stmt_ssa_supported(stmt: &TypedStmt, extra_reject: &impl Fn(&TypedStmt) -> bool) -> bool {
    if extra_reject(stmt) {
        return false;
    }
    match stmt {
        TypedStmt::Print { items } => items.iter().all(|i| match i {
            TypedPrintItem::Expr(e, _) => expr_ssa_supported(e),
            TypedPrintItem::Str(_, _) => true,
        }),
        // eprint is not in the v1 SSA subset — always route to tree.
        TypedStmt::EPrint { .. } => false,
        TypedStmt::Let { ty, expr, .. } | TypedStmt::Reassign { ty, expr, .. } => {
            ssa_type_supported(ty) && expr_ssa_supported(expr)
        }
        TypedStmt::Drop { ty, .. } => ssa_type_supported(ty),
        TypedStmt::Discard { expr } => expr_ssa_supported(expr),
        TypedStmt::Return { expr } => expr_ssa_supported(expr),
        TypedStmt::Assert { expr, .. } | TypedStmt::Prove { expr } => {
            expr_ssa_supported(expr)
        }
        TypedStmt::If { cond, then_body, else_body } => {
            expr_ssa_supported(cond)
                && stmts_ssa_supported(then_body, extra_reject)
                && stmts_ssa_supported(else_body, extra_reject)
        }
        TypedStmt::While { cond, body, .. } => {
            expr_ssa_supported(cond) && stmts_ssa_supported(body, extra_reject)
        }
        // `downto` (descending) for-loops aren't lowered by the SSA
        // pass yet -- route through tree-C / tree-LLVM, which fully
        // support them. Ascending `to` loops are unaffected. Same
        // exclusion for a non-default `step` (L29 follow-up,
        // 2026-08-23): `step` is always present at this typed level
        // (defaults to a typed `Int(1)` constant), so "no step
        // clause in the source" is "step's constant is exactly 1".
        TypedStmt::For { start, end, step, body, descending, .. } => {
            !descending
                && step.constant == Some(vani::ir::TypedConst::Int(1))
                && expr_ssa_supported(start)
                && expr_ssa_supported(end)
                && stmts_ssa_supported(body, extra_reject)
        }
        TypedStmt::ForIter { collection_ty, consumes, element_ty, body, .. } => {
            // Consuming `for x in xs` over a Vec of non-Copy
            // elements: the SSA lowerer never emits a Drop for
            // the consumed collection, leaving the outer buffer
            // leaked (and there is no IR shape for "free the
            // outer buffer only, skip the per-element walk").
            // Route through tree-LLVM/tree-C which now handles
            // it directly via `emit_for_iter`. Closure #159.
            let consume_owned_vec = *consumes
                && matches!(collection_ty, Type::Vec(_))
                && !element_ty.is_copy();
            if consume_owned_vec {
                return false;
            }
            ssa_type_supported(collection_ty)
                && stmts_ssa_supported(body, extra_reject)
        }
        TypedStmt::TaskSpawn { body, .. } => stmts_ssa_supported(body, extra_reject),
        TypedStmt::TaskJoin { .. } => true,
        // No SSA-backend lowering yet -- routes through the tree
        // backends, which fully support it (see backend_c.rs /
        // backend_llvm.rs). Matches ssa.rs::lower_stmt's own
        // defensive error arm for `Detach`, which should never
        // actually run because of this gate.
        TypedStmt::Detach { .. } => false,
        // Same gate as `Detach` just above -- no SSA-backend
        // lowering yet for `cancel`. Matches ssa.rs::lower_stmt's
        // own defensive error arm for `Cancel`.
        TypedStmt::Cancel { .. } => false,
        TypedStmt::ForIterShallowFree { .. } => true,
        // `unsafe(reason = "...")` blocks route through the tree
        // backends in v1 of Layer 1.1 — the tree backends emit the
        // reason as machine-readable deviation metadata, while the
        // SSA backends drop unknown HintKind variants silently
        // today. Wiring SSA emission for `HintKind::UnsafeBegin`
        // is a small follow-up; not needed for the v1 acceptance
        // tests (none of the Arc-or-Layer roadmap targets routes
        // unsafe-bearing functions through SSA today).
        TypedStmt::UnsafeBlock { .. } => false,
        TypedStmt::IndexAssign { base_ty, index, value, .. } => {
            ssa_type_supported(base_ty)
                && expr_ssa_supported(index)
                && expr_ssa_supported(value)
        }
        // FieldAssign currently has no SSA lowering — route
        // through the tree backend. T1.2 phase 2a follow-up.
        TypedStmt::FieldAssign { .. } => false,
        TypedStmt::Break { .. } | TypedStmt::Continue { .. } => true,
    }
}

fn expr_ssa_supported(expr: &TypedExpr) -> bool {
    if !ssa_type_supported(&expr.ty) {
        return false;
    }
    match &expr.kind {
        TypedExprKind::ZeroValue => false,
        TypedExprKind::Binary { left, right, .. } => {
            expr_ssa_supported(left) && expr_ssa_supported(right)
        }
        TypedExprKind::Unary { expr: e, .. } => expr_ssa_supported(e),
        TypedExprKind::Cast { expr: e, .. } => expr_ssa_supported(e),
        TypedExprKind::Index { array, index, .. } => {
            expr_ssa_supported(array) && expr_ssa_supported(index)
        }
        TypedExprKind::Len { array, .. } => expr_ssa_supported(array),
        TypedExprKind::Call { name, args, .. } => {
            // `push_mut` (the in-place `push(mut ref xs, v)`
            // form), `pop` (in-place `pop(mut ref xs)`), and
            // `sort` / `sort_by` (in-place on `Vec<i64>`) all
            // operate through a Vec pointer and have no
            // SSA-backend lowering yet — route through the
            // tree backend.
            if name == "push_mut" || name == "push_unchecked" || name == "pop"
                || name == "sort" || name == "sort_by" || name == "sort_desc"
                || name == "vec_swap" || name == "vec_remove_at"
                || name == "vec_replace_all"
                || name == "reverse" || name == "dedup"
                || name == "find" || name == "contains"
                || name == "binary_search"
                || name == "swap_remove" || name == "insert"
                || name == "clear"
                // set(mut ref v, i, val) in-place write: no SSA backend lowering yet.
                || name == "set_mut"
                // vec_fill: only wired in tree-LLVM backend.
                || name == "vec_fill"
                || name == "str_contains" || name == "str_starts_with"
                || name == "str_ends_with" || name == "str_trim"
                || name == "str_replace" || name == "str_split"
                || name == "str_index_of"
                || name == "substring"
                || name == "str_repeat"
                || name == "str_to_upper" || name == "str_to_lower"
                || name == "parse_bool"
                || name == "str_join"
                || name == "str_pad_left" || name == "str_pad_right"
                || name == "str_lines"
                || name == "str_chars" || name == "str_reverse"
                || name == "str_strip_prefix" || name == "str_strip_suffix"
                || name == "str_count_char"
                || name == "i64_to_str"
                || name == "f64_to_str"
                || name == "bool_to_str"
                || name == "parse_int"
                || name == "parse_float"
                || name == "pow" || name == "sqrt"
                || name == "sin" || name == "cos" || name == "tan"
                || name == "floor" || name == "ceil" || name == "abs"
                || name == "log" || name == "log2" || name == "log10"
                || name == "exp" || name == "atan2"
                || name == "f64_is_nan" || name == "f64_is_inf"
                || name == "f64_is_finite"
                || name == "f64_pi" || name == "f64_e"
                || name == "f64_inf" || name == "f64_nan"
                || name == "f64_round" || name == "f64_trunc_to_i64"
                || name == "i64_gcd" || name == "i64_lcm" || name == "i64_pow"
                || name == "i64_abs_diff" || name == "i64_signum"
                || name == "f64_signum"
                || name == "is_ascii_digit" || name == "is_ascii_alpha"
                || name == "is_ascii_alphanumeric" || name == "is_ascii_whitespace"
                || name == "i64_count_set_bits"
                || name == "i64_leading_zeros"
                || name == "i64_trailing_zeros"
                || name == "i64_bswap"
                || name == "i64_rotate_left"
                || name == "i64_rotate_right"
                || name == "f64_to_bits" || name == "f64_from_bits"
                || name == "i64_min_value" || name == "i64_max_value"
                || name == "f64_max_finite"
                || name == "i64_div_floor" || name == "i64_mod_floor"
                || name == "f64_lerp" || name == "f64_clamp01"
                || name == "i64_log2_floor" || name == "i64_log2_ceil"
                || name == "i64_is_power_of_2" || name == "i64_next_power_of_2"
                || name == "i64_saturating_add"
                || name == "i64_saturating_sub"
                || name == "i64_saturating_mul"
                || name == "i64_min" || name == "i64_max" || name == "i64_clamp"
                || name == "f64_min" || name == "f64_max" || name == "f64_clamp"
                || name == "i64_isqrt"
                || name == "f64_hypot"
                || name == "f64_to_radians" || name == "f64_to_degrees"
                || name == "asin" || name == "acos" || name == "atan"
                || name == "sinh" || name == "cosh" || name == "tanh"
                || name == "f64_epsilon"
                || name == "f64_min_positive" || name == "f64_min_subnormal"
                || name == "f64_copysign" || name == "f64_fma"
                || name == "f64_remainder"
                || name == "f64_is_normal" || name == "f64_is_subnormal"
                || name == "f64_sign_bit"
                || name == "f64_next_up" || name == "f64_next_down"
                || name == "i64_div_ceil" || name == "i64_div_round"
                || name == "f64_trunc" || name == "f64_frac"
                || name == "i64_count_digits" || name == "i64_log10_floor"
                || name == "i64_log10_ceil" || name == "i64_pow_mod"
                || name == "i64_is_prime" || name == "i64_factorial"
                || name == "i64_fibonacci" || name == "i64_binomial"
                || name == "i64_perm" || name == "i64_avg"
                || name == "i64_wrap" || name == "f64_wrap"
                || name == "f64_mod_floor"
                || name == "i64_min_3" || name == "i64_max_3"
                || name == "f64_min_3" || name == "f64_max_3"
                || name == "f64_sigmoid" || name == "f64_softsign"
                || name == "f64_step" || name == "f64_smoothstep"
                || name == "f64_smoothstep5"
                || name == "f64_inv_lerp" || name == "f64_chebyshev"
                || name == "f64_l1_norm" || name == "i64_isqrt_ceil"
                || name == "i64_is_perfect_square"
                || name == "i64_divisor_count"
                || name == "i64_divisor_sum"
                || name == "i64_totient" || name == "i64_radical"
                || name == "i64_next_prime" || name == "i64_prev_prime"
                || name == "i64_mod_inverse"
                || name == "i64_set_bit" || name == "i64_clear_bit"
                || name == "i64_toggle_bit" || name == "i64_test_bit"
                || name == "i64_byte_at" || name == "i64_set_byte"
                || name == "i64_count_leading_ones"
                || name == "i64_count_trailing_ones"
                || name == "i64_parity" || name == "i64_mod_pos"
                || name == "i64_cube_root"
                || name == "f64_pow_int" || name == "f64_round_to_multiple"
                || name == "f64_quadratic_root"
                || name == "i64_reverse_bits"
                || name == "f64_relu" || name == "f64_leaky_relu"
                || name == "f64_softplus"
                || name == "f64_swish" || name == "f64_logit"
                || name == "f64_sinc" || name == "f64_safe_div"
                || name == "f64_safe_sqrt" || name == "i64_safe_div"
                || name == "f64_safe_log" || name == "f64_geometric_mean"
                || name == "f64_harmonic_mean" || name == "f64_quadratic_mean"
                || name == "f64_log_b"
                || name == "f64_erf" || name == "f64_erfc"
                || name == "f64_tgamma" || name == "f64_lgamma"
                || name == "f64_cbrt" || name == "f64_expm1"
                || name == "f64_log1p"
                || name == "f64_exp2" || name == "f64_exp10"
                || name == "f64_inv_sqrt" || name == "f64_round_to"
                || name == "f64_sec" || name == "f64_csc" || name == "f64_cot"
                || name == "f64_normal_pdf" || name == "f64_normal_cdf"
                || name == "f64_lerp_clamp"
                || name == "f64_atan2_deg" || name == "f64_uniform_random"
                || name == "f64_inv_smoothstep" || name == "f64_atan_deg"
                || name == "f64_asin_deg" || name == "f64_acos_deg"
                || name == "f64_sec_deg" || name == "f64_csc_deg"
                || name == "f64_cot_deg"
                || name == "str_is_ascii" || name == "str_is_digit_only"
                || name == "str_is_alpha_only" || name == "str_is_alphanumeric_only"
                || name == "str_is_whitespace_only" || name == "str_is_empty"
                || name == "f64_rgb_to_grayscale"
                || name == "i64_pack_rgb"
                || name == "i64_unpack_rgb_r"
                || name == "i64_unpack_rgb_g"
                || name == "i64_unpack_rgb_b"
                || name == "f64_remap"
                || name == "str_byte_at" || name == "str_len_bytes"
                || name == "str_copy_to"
                || name == "str_starts_with_byte"
                || name == "str_ends_with_byte"
                || name == "str_byte_count"
                || name == "str_index_of_byte"
                || name == "str_last_index_of_byte"
                || name == "str_count_ascii_digits"
                || name == "str_count_ascii_alpha"
                || name == "str_count_ascii_alphanumeric"
                || name == "str_count_ascii_whitespace"
                || name == "str_count_ascii_upper"
                || name == "str_count_ascii_lower"
                || name == "str_count_ascii_punct"
                || name == "str_count_ascii_control"
                || name == "str_first_byte" || name == "str_last_byte"
                || name == "seed_rng" || name == "rand_i64"
                || name == "rand_in_range"
                || name == "rand_f64" || name == "rand_in_range_f64"
                || name == "rand_bool" || name == "rand_choice"
                || name == "rand_normal"
                || name == "sleep_ms"
                || name == "tcp_listen" || name == "tcp_socket_port"
                || name == "tcp_accept" || name == "tcp_connect_local"
                || name == "tcp_send_str" || name == "tcp_recv"
                || name == "tcp_send_buf" || name == "tcp_close"
                || name == "epoll_new" || name == "epoll_add_read"
                || name == "epoll_wait_one" || name == "epoll_close"
                || name == "tcp_set_nonblocking"
                || name == "tcp_accept_nb" || name == "tcp_recv_nb"
                || name == "io_recv_async" || name == "io_send_async"
                || name == "io_accept_async"
                || name == "sleep_ms_async" || name == "sleep_ms_finish"
                || name == "vec_chunks" || name == "vec_windows"
                || name == "vec_flatten" || name == "vec_group_by_value"
                || name == "vec_running_mean" || name == "vec_intersperse"
                || name == "hash_i64" || name == "hash_f64"
                || name == "hash_str" || name == "hash_combine"
                || name == "hash_combine_3"
                || name == "hash_combine_4"
                || name == "hash_pair" || name == "hash_triple"
                || name == "f64_hash_pair" || name == "f64_hash_triple"
                || name == "str_hash_pair" || name == "str_hash_triple"
                || name == "siphash_i64" || name == "siphash_str"
                || name == "heap_push" || name == "heap_pop"
                || name == "heap_peek" || name == "heapify"
                || name == "deque_new"
                || name == "deque_push_back" || name == "deque_push_front"
                || name == "deque_pop_back" || name == "deque_pop_front"
                || name == "deque_peek_back" || name == "deque_peek_front"
                || name == "deque_len" || name == "deque_clear"
                || name == "hashset_new" || name == "hashset_insert"
                || name == "hashset_contains" || name == "hashset_remove"
                || name == "hashset_len" || name == "hashset_clear"
                || name == "hashmap_new" || name == "hashmap_insert"
                || name == "hashmap_get" || name == "hashmap_contains_key"
                || name == "hashmap_remove"
                || name == "hashmap_len" || name == "hashmap_clear"
                || name == "btreeset_new" || name == "btreeset_insert"
                || name == "btreeset_contains" || name == "btreeset_remove"
                || name == "btreeset_len" || name == "btreeset_range"
                || name == "btreeset_min" || name == "btreeset_max"
                || name == "btreeset_clear"
                || name == "btreemap_new" || name == "btreemap_insert"
                || name == "btreemap_get" || name == "btreemap_contains_key"
                || name == "btreemap_remove" || name == "btreemap_len"
                || name == "btreemap_range_keys" || name == "btreemap_range_values"
                || name == "btreemap_min_key" || name == "btreemap_max_key"
                || name == "btreemap_clear"
                || name == "vec_map" || name == "vec_fold" || name == "vec_filter"
                || name == "vec_position"
                || name == "vec_count_if"
                || name == "vec_max_by" || name == "vec_min_by"
                || name == "vec_zip_with"
                || name == "vec_range" || name == "vec_repeat"
                || name == "vec_extend" || name == "vec_concat"
                || name == "vec_reverse_copy" || name == "vec_unique"
                || name == "vec_iota"
                || name == "vec_first" || name == "vec_last"
                || name == "vec_running_sum"
                || name == "vec_cumulative_max"
                || name == "vec_cumulative_min"
                || name == "vec_running_product"
                || name == "vec_running_xor"
                || name == "vec_running_and"
                || name == "vec_running_or"
                || name == "vec_all_equal"
                || name == "vec_is_sorted_asc"
                || name == "vec_is_sorted_desc"
                || name == "vec_is_palindrome"
                || name == "vec_sliding_max"
                || name == "vec_sliding_min"
                || name == "vec_sliding_sum"
                || name == "vec_sliding_product"
                || name == "vec_abs"
                || name == "vec_negate"
                || name == "vec_signum"
                || name == "vec_square"
                || name == "vec_add_scalar"
                || name == "vec_sub_scalar"
                || name == "vec_mul_scalar"
                || name == "vec_div_scalar"
                || name == "vec_eq_mask"
                || name == "vec_ne_mask"
                || name == "vec_lt_mask"
                || name == "vec_le_mask"
                || name == "vec_gt_mask"
                || name == "vec_ge_mask"
                || name == "vec_min_with_scalar"
                || name == "vec_max_with_scalar"
                || name == "vec_clamp_scalar"
                || name == "vec_add_pairwise"
                || name == "vec_sub_pairwise"
                || name == "vec_mul_pairwise"
                || name == "vec_min_pairwise"
                || name == "vec_max_pairwise"
                || name == "vec_mod_scalar"
                || name == "vec_pow_scalar"
                || name == "vec_shl_scalar"
                || name == "vec_shr_scalar"
                || name == "vec_rotate_left"
                || name == "vec_rotate_right"
                || name == "vec_shift_left"
                || name == "vec_shift_right"
                || name == "vec_subset_of"
                || name == "vec_disjoint"
                || name == "vec_equal_set"
                || name == "vec_equal_seq"
                || name == "vec_diff"
                || name == "vec_pad_left"
                || name == "vec_pad_right"
                || name == "vec_replace_value"
                || name == "vec_count_distinct"
                || name == "vec_indices_of_value"
                || name == "vec_dedup_consecutive"
                || name == "vec_mean"
                || name == "vec_merge_sorted"
                || name == "vec_insert_sorted"
                || name == "vec_is_sorted_unique"
                || name == "vec_range_span"
                || name == "vec_mode"
                || name == "vec_kth_smallest"
                || name == "vec_median"
                || name == "vec_dot"
                || name == "vec_intersect" || name == "vec_difference" || name == "vec_union"
                || name == "option_unwrap_or"
                || name == "option_is_some" || name == "option_is_none"
                || name == "option_map"
                || name == "option_filter" || name == "option_or"
                || name == "option_and_then"
                || name == "option_unwrap_or_f64"
                || name == "option_is_some_f64" || name == "option_is_none_f64"
                || name == "vec_take" || name == "vec_drop" || name == "vec_map_fold"
                || name == "vec_take_while" || name == "vec_drop_while"
                || name == "vec_filter_fold" || name == "vec_map_filter"
                || name == "vec_map_filter_fold"
                || name == "vec_sum" || name == "vec_product"
                || name == "vec_min" || name == "vec_max"
                || name == "vec_argmin" || name == "vec_argmax"
                || name == "vec_count_value"
                || name == "vec_index_of_value"
                || name == "vec_last_index_of_value"
                || name == "vec_count" || name == "vec_any" || name == "vec_all"
                || name == "vec_chain"
                || name == "union_find_new" || name == "union_find_union"
                || name == "union_find_find" || name == "union_find_connected"
                || name == "union_find_count" || name == "union_find_clear"
                || name == "binary_heap_new" || name == "binary_heap_push"
                || name == "binary_heap_pop" || name == "binary_heap_peek"
                || name == "binary_heap_len" || name == "binary_heap_clear"
                || name == "bloom_filter_new" || name == "bloom_filter_insert"
                || name == "bloom_filter_contains" || name == "bloom_filter_len"
                || name == "bloom_filter_count" || name == "bloom_filter_clear"
                || name == "bst_new" || name == "bst_insert"
                || name == "bst_contains" || name == "bst_remove"
                || name == "bst_len" || name == "bst_min" || name == "bst_max"
                || name == "bst_clear"
                || name == "graph_new" || name == "graph_add_edge"
                || name == "graph_num_nodes" || name == "graph_num_edges"
                || name == "graph_bfs_reach" || name == "graph_dfs_reach"
                || name == "graph_dijkstra"
                || name == "graph_has_cycle" || name == "graph_mst_kruskal"
                || name == "graph_mst_prim"
                || name == "graph_astar" || name == "graph_topo_sort"
                || name == "graph_clear"
                || name == "trie_new" || name == "trie_insert"
                || name == "trie_contains" || name == "trie_starts_with"
                || name == "trie_delete"
                || name == "trie_len" || name == "trie_node_count"
                || name == "trie_clear"
                || name == "skiplist_new" || name == "skiplist_insert"
                || name == "skiplist_contains" || name == "skiplist_remove"
                || name == "skiplist_len"
                || name == "skiplist_min" || name == "skiplist_max"
                || name == "skiplist_clear"
                // 2026-08-13: no SSA-backend lowering for the new
                // non-blocking stdin readiness poll yet -- tree-LLVM
                // and tree-C both have it (see backend_llvm.rs /
                // backend_c.rs). Without this exclusion, calls to it
                // silently fell through to the SSA backend's
                // "unrecognized builtin -> treat as a user fn" path,
                // emitting an uncallable `@fn_stdin_ready_within_ms`
                // reference -- caught by
                // stdin_ready_within_ms_does_not_wait_past_its_timeout
                // in tests/run_end_to_end.rs.
                || name == "stdin_ready_within_ms"
                // Test-fw Phase F (2026-08-14): same gap the
                // `stdin_ready_within_ms` comment above already
                // documents -- no SSA-backend lowering for these,
                // tree-C/tree-LLVM only (see backend_c.rs's
                // `emit_call`/backend_llvm.rs's `TypedExprKind::Call`
                // arm). Without this exclusion these would silently
                // fall through to the SSA backend's "unrecognized
                // builtin -> treat as a user fn" path.
                || name == "assert_eq_i64" || name == "assert_eq_f64"
                || name == "assert_eq_bool" || name == "assert_eq_str"
                // Dhruva OS round 42: wrapping_add/sub/mul (explicit
                // mod-2^N arithmetic opt-in for any integer width,
                // added because the default checked +/-/* traps on
                // overflow for ALL integer types including unsigned --
                // an intentional ASIL-D/DO-178C-style safety default,
                // see the overflow-helper comment in backend_c.rs).
                // No SSA-backend lowering yet -- tree-C/tree-LLVM only.
                || name == "wrapping_add" || name == "wrapping_sub"
                || name == "wrapping_mul"
            {
                return false;
            }
            args.iter().all(expr_ssa_supported)
        }
        TypedExprKind::CallIndirect { callee, args } => {
            expr_ssa_supported(callee) && args.iter().all(expr_ssa_supported)
        }
        TypedExprKind::ArrayLit { elements } => {
            elements.iter().all(expr_ssa_supported)
        }
        TypedExprKind::Int(_)
        | TypedExprKind::Float(_)
        | TypedExprKind::Bool(_)
        | TypedExprKind::Str(_)
        | TypedExprKind::Var(_)
        | TypedExprKind::Ref { .. }
        | TypedExprKind::RefMut { .. }
        | TypedExprKind::FnRef { .. } => true,
        // Tuples flow through the tree backends; SSA lowering
        // surfaces LowerError which routes here. Mark
        // unsupported so the SSA gate falls back early. T1.1.
        TypedExprKind::Tuple { .. } | TypedExprKind::TupleAccess { .. } => false,
        // Structs likewise fall back to tree backends until
        // SSA support lands (T1.2 follow-up).
        TypedExprKind::StructLit { .. } | TypedExprKind::FieldAccess { .. } => false,
        // Enums + match also fall through to tree backends
        // for now. T1.3 follow-up.
        TypedExprKind::EnumVariant { .. }
        | TypedExprKind::EnumVariantWithPayload { .. }
        | TypedExprKind::Match { .. } => false,
        // If-expressions route through tree backends. T4.
        TypedExprKind::IfExpr { .. } => false,
        // Block expressions route through tree backends in
        // v1 (SSA lowering can be added in a follow-up).
        TypedExprKind::Block { .. } => false,
        // Struct field-borrow routes through tree backends —
        // SSA doesn't model field-paths yet. T1.2 phase 2b
        // follow-up.
        TypedExprKind::RefField { .. } | TypedExprKind::RefMutField { .. } => false,
        // `mut ref vec[i]` is tree-backend only (A4.3 v1 lift).
        TypedExprKind::RefMutIndex { .. } => false,
        // `dyn Iface` method dispatch / coercion route
        // through tree backends; SSA vtable lowering lands
        // with Phase 3.
        TypedExprKind::DynDispatch { .. } | TypedExprKind::DynCoerce { .. } => false,
        // Forall is proof-only; never reaches codegen.
        TypedExprKind::Forall { .. } => false,
        // Task spawn/join expressions (BUG-21 Path B) route
        // through tree backends only — ssa.rs's lowering
        // explicitly rejects them (see `lower_expr_to_operand`).
        TypedExprKind::TaskSpawnCall { .. } | TypedExprKind::TaskJoinExpr { .. } => false,
    }
}

/// Try the SSA-driven C backend first; fall back to the
/// tree-based path if the SSA pipeline doesn't yet cover a
/// feature the program uses (Vec/Channel/FnPtr/Atomic/etc.).
/// Once SSA-C reaches feature parity, the fallback can go.
fn emit_c_via_ssa(ir: &TypedProgram) -> String {
    let trace = std::env::var_os("VANIC_SSA_TRACE").is_some();
    if ssa_path_supports(ir, ssa_c_extra_reject) {
        let (module, lower_errs) = lower_program(ir);
        if lower_errs.is_empty() {
            match ssa_backend_c::emit(&module) {
                Ok(c) => {
                    if trace { eprintln!("[ssa] c: SSA path"); }
                    return c;
                }
                Err(e) => if trace { eprintln!("[ssa] c: emit fallback: {}", e); },
            }
        } else if trace {
            eprintln!("[ssa] c: lower fallback: {:?}", lower_errs.iter().map(|e| &e.message).collect::<Vec<_>>());
        }
    } else if trace {
        eprintln!("[ssa] c: gate rejected");
    }
    CBackend.emit(ir)
}

/// Same dual-path strategy for the LLVM backend.
fn emit_llvm_via_ssa(ir: &TypedProgram) -> String {
    // T1.3 phase 2b: payloaded enums need tagged-union codegen.
    // Tree-LLVM now supports them (closure #90); SSA-LLVM
    // doesn't. Force the tree-LLVM path for payloaded
    // programs.
    let has_payloaded_enum = ir
        .enums
        .iter()
        .any(|e| e.payload_types.iter().any(|p| p.is_some()));
    // VANIC_SSA_TRACE=1: say why a program left the SSA path (2026-12-25).
    let trace = std::env::var_os("VANIC_SSA_TRACE").is_some();
    if !has_payloaded_enum && ssa_path_supports(ir, ssa_llvm_extra_reject) {
        let (module, lower_errs) = lower_program(ir);
        if lower_errs.is_empty() {
            match ssa_backend_llvm::emit(&module) {
                Ok(ll) => {
                    if trace { eprintln!("[ssa] llvm: SSA path"); }
                    return ll;
                }
                Err(e) => if trace { eprintln!("[ssa] llvm: emit fallback: {}", e); },
            }
        } else if trace {
            eprintln!("[ssa] llvm: lower fallback: {:?}", lower_errs.iter().map(|e| &e.message).collect::<Vec<_>>());
        }
    } else if trace {
        eprintln!("[ssa] llvm: gate rejected (payloaded enum: {})", has_payloaded_enum);
    }
    LlvmBackend.emit(ir)
}
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

const HELP: &str = "\
vanic — vāṇी language compiler driver
                  (legacy alias: `intentc`; identical binary)

USAGE:
    vanic <COMMAND> [ARGS]
        # or: intentc <COMMAND> [ARGS]  (legacy)

COMMANDS:
    check <path>... [--json] [--no-verify] [--smt-debug]
        [--big-o[=<auto|force|off>]] [--dump-fingerprints]
        [--coverage] [--emit-coverage-issue]
                                          Type-check one or more sources.
                                          Paths may be files or directories
                                          (the latter expand recursively to
                                          *.vani descendants). With --json,
                                          a single combined diagnostics
                                          object on stdout collects all
                                          findings across every file. With
                                          --no-verify, the SMT verifier
                                          is skipped for fast iteration
                                          (runtime guards stay in place);
                                          same effect as VANIC_NO_VERIFY=1
                                          (or legacy INTENTC_NO_VERIFY=1).
                                          With --smt-debug, every SMT query
                                          and z3 response is dumped to
                                          stderr (also via VANIC_SMT_DEBUG=1
                                          or legacy INTENTC_SMT_DEBUG=1).
                                          With --big-o[=mode], print a Big-O
                                          complexity annotation per fn:
                                          auto (default) skips O(1); force
                                          includes every fn; off is no-op.
                                          With --dump-fingerprints, print
                                          this program's feature-combination
                                          coverage fingerprints (one per
                                          line, sorted) instead of 'ok:' --
                                          see src/coverage.rs's doc comment.
                                          With --coverage, score this
                                          program's feature combinations
                                          against the baked-in corpus
                                          database (0-100) and list any
                                          untested ones. With
                                          --emit-coverage-issue (implies
                                          --coverage), if the score is
                                          below 100, draft a GitHub issue
                                          markdown file locally and print
                                          the exact 'gh issue create'
                                          command -- vanic never files
                                          or sends anything on its own;
                                          you decide whether to run it.
    coverage-gaps [--json]           List candidate feature-combination
                                          fingerprints the baked-in
                                          coverage database has NO
                                          record of -- no file needed,
                                          purely mined from the
                                          database itself (cross every
                                          known container/operation
                                          pair against every element
                                          shape ever seen). A list of
                                          hypotheses worth trying, not
                                          confirmed bugs -- see
                                          src/coverage.rs's doc
                                          comment.
    emit <file.vani> [--backend=<c|llvm>] [-o out]
        [--big-o[=<auto|force|off>]]
                                          Emit lowered source for a program.
                                          --backend defaults to 'llvm'. Pass
                                          --backend=c for the legacy C output.
                                          With --big-o, a per-fn complexity
                                          comment block is prepended to the
                                          emitted artifact.
    emit-c <file.vani> [-o out.c]       Legacy alias for 'emit --backend=c'.
                                          Kept for back-compat.
    run <file.vani> [--backend=<c|llvm>]
        [--link-with PATH ...]            Compile and run a program. Default
        [-l<name> ...]                    backend is 'llvm' (emits LLVM IR
        [--big-o[=<auto|force|off>]]      and runs it via $LLI or `lli`).
        [--target=<triple>]               With --backend=c, invokes $CC or
                                          `cc` on the C output.
                                          --link-with / -l<name> require
                                          --backend=c (LLVM-JIT auto-resolves
                                          host symbols). --big-o prints per-fn
                                          complexity to stderr before running.
                                          --target=<triple> cross-targets:
                                          bare-metal triples (*-none-eabi /
                                          *-elf) produce an ELF and run via
                                          QEMU if available (QEMU_<ARCH> or
                                          qemu-<arch>-static on PATH).
    build <file.vani> [-o out]          AOT-compile to a native binary.
          [--link-with PATH ...]          Lowers via the LLVM backend, calls
          [-l<name> ...]                  $LLC (or `llc`) for object code,
          [--target=<triple>]             then $CC (or `cc`) to link with
          [--no-std]                      libc. Output defaults to the
                                          source file's stem in the cwd.
                                          --target=<triple> cross-compiles:
                                          passes --mtriple to llc and uses
                                          $CROSS_CC or <triple>-gcc as the
                                          cross linker. Bare-metal triples
                                          (*-none-eabi / *-elf) also
                                          suppress libc/libm/OpenMP flags
                                          and auto-activate --no-std.
                                          --link-with adds an extra object
                                          or source file to the link line
                                          (e.g. foo.o, foo.c) for `extern
                                          \"C\" fn` whose body lives in a
                                          separately-compiled translation
                                          unit. -l<name> forwards a system
                                          library flag (e.g. -lm) to cc.
    tokens <file.vani>                  Dump the token stream (debug).
    ast <file.vani>                     Dump the parsed AST (debug). Skips
                                          type checking.
    ir <file.vani>                      Dump the typed IR (debug). Runs the
                                          checker; what the backends see.
    deviations <file.vani> [--format=<csv|json|text>] [--out=<file>]
                                          Extract every `unsafe(reason = \"...\")`
                                          block as a structured deviation record.
                                          The audit artifact for ASIL-D / DO-178C /
                                          IEC 62304 / MISRA sign-off. Default
                                          --format=text writes a human-readable
                                          summary to stdout; --format=csv / json
                                          produce machine-readable formats. With
                                          --out, writes to that file instead.
    stack-depth <file.vani> [--format=<csv|json|text>] [--max=<bytes>] [--entry=<fn>]
                                          Per-function frame-size estimates +
                                          max stack depth reachable from each
                                          entry-point. Detects unbounded
                                          recursion (or recursion via cycle).
                                          With --max=<bytes>, exits 1 if any
                                          entry-point exceeds the budget (or
                                          is unbounded). With --entry=<fn>,
                                          only reports for that entry-point.
    acyclicity <file.vani> [--format=<csv|json|text>]
                                          Prove the call graph has no cycles
                                          (modulo `#[bounded(N)]`-annotated
                                          members). Catches mutual recursion
                                          that single-fn checks miss. Required
                                          by DO-178C / ASIL-D. Exit 1 on
                                          violation.
    audit-pack <file.vani> [--out=<file.md>] [--max-stack=<bytes>] [--max-complexity=<N>]
                                          Run all six audit reports
                                          (deviations / stack-depth /
                                          acyclicity / hashmap-usage /
                                          complexity / safety-attrs) and
                                          bundle them into a single Markdown
                                          document. With --out, writes the
                                          file; otherwise prints to stdout.
                                          Exit 1 if any hard-gate exceeds
                                          its bound (--max-stack /
                                          --max-complexity / acyclicity).
    safety-attrs <file.vani> [--format=<csv|json|text>]
                                          Per-function listing of every
                                          safety annotation (composite tags
                                          + primitives + budgets). Reviewer-
                                          friendly audit pack: one row per
                                          fn, columns for each #[...] /
                                          standard / budget. No exit-code
                                          gate; pair with `complexity` /
                                          `stack-depth` for full coverage.
    complexity <file.vani> [--max=<N>] [--format=<csv|json|text>]
                                          Per-function McCabe cyclomatic
                                          complexity. With --max=<N>, exits 1
                                          if any fn exceeds N. MISRA / ISO
                                          26262 / DO-178C reviews use this as
                                          the standard branch-depth ceiling.
    audit-safety <file.vani> [--format=<json|text>]
                                          Verifies #[bounded_stack]/#[wcet]
                                          coverage is complete wherever a fn is
                                          actually eligible for it (not 100%
                                          attribute presence -- fn-pointer
                                          params and unbounded loops/recursion
                                          are legitimately exempt). Exit 1 on
                                          any gap. Vendored [deps] functions
                                          are excluded. This is what `vanic
                                          publish` runs before building the
                                          tarball; also usable standalone.
    hashmap-usage <file.vani> [--format=<csv|json|text>]
                                          Surface every HashMap<K, V> pair the
                                          program uses, with the mangled bundle
                                          tag (`intent_hashmap_<K>_<V>`). Audit
                                          artifact for embedded teams reviewing
                                          HashMap shapes; consumed by per-
                                          (K, V) bundle emitters in ARC 1.4/1.5.
    fmt <path>... [--check|--in-place]
                                          Pretty-print canonical source.
                                          // comments are preserved. Paths
                                          may be files or directories (the
                                          latter expand recursively to
                                          *.vani descendants; dot-dirs
                                          skipped).
                                          Default writes to stdout (single-
                                          file only); --check exits 1 if
                                          any file is not canonical;
                                          --in-place rewrites each file
                                          (mtime stable when canonical).
    test [<path>...] [--json] [--smt-debug] Compile + run each path via the
        [--filter=<substring>]             LLVM backend, treating exit 0 as
        [--test-threads=<N>]               pass. Paths may be files or
                                          directories (the latter expand
                                          recursively to *.vani
                                          descendants; dot-dirs skipped).
                                          With no path at all, defaults to
                                          the enclosing vani.toml package
                                          root (error if none found) --
                                          `cd`-and-run like `cargo test`.
                                          A file with one or more #[test]
                                          fns runs harness mode instead:
                                          each fn in its own process
                                          (`test NAME ... ok`/`FAILED`),
                                          so one failing assert doesn't
                                          kill the rest of the file's
                                          suite -- works even if the file
                                          also has a real fn main (fn main
                                          stays what `vanic run`/`build`
                                          use). A harness fn also marked
                                          `#[should_panic]` passes iff it
                                          exits non-zero (fails with `did
                                          not panic as expected` on a
                                          clean exit). Every discovered
                                          test/file across every path runs
                                          concurrently (bounded by
                                          available CPU parallelism, or
                                          --test-threads=<N> to force a
                                          specific worker count -- =1 for
                                          fully serial); output is still
                                          grouped and ordered by file
                                          exactly as if run serially, only
                                          the actual compiling+running
                                          happens in parallel. Output per
                                          file plus a summary; exits 1 if
                                          any failed. With --json, a
                                          machine-readable results object
                                          is printed on stdout instead of
                                          human lines. With
                                          --filter=<substring>, only runs
                                          tests/files whose label contains
                                          the substring (plain substring
                                          match, not a glob; matches
                                          `cargo test <substring>`). With
                                          --smt-debug, every SMT query
                                          and z3 response is dumped to
                                          stderr (also via VANIC_SMT_DEBUG=1
                                          or legacy INTENTC_SMT_DEBUG=1).

    apply-publisher [--accept-agreement]   Apply to become a Kosh publisher.
                                          Without the flag: fetches and prints
                                          the Publisher Agreement.
                                          With --accept-agreement: reads your
                                          gh identity, opens a GitHub issue in
                                          kosh-index recording your acceptance,
                                          and waits for operator approval.
                                          Requires `gh` CLI + `gh auth login`.

    registry-approve <username>            [Operator only] Approve a pending
                                          publisher application. Moves the user
                                          from pending_publishers to
                                          allowed_publishers in governance.json.

    registry-blacklist <username>          [Operator only] Blacklist a publisher.
           [--reason=<text>]              Removes from allowed/pending lists,
                                          adds to blacklisted with date +
                                          reason. Default reason: policy
                                          violation.

    publish [--allow-partial-safety-coverage]
                                          Publish the current package to the
                                          Kosh registry. Reads [package].name
                                          and [package].version from vani.toml,
                                          runs the same check as `vanic
                                          audit-safety` and refuses to publish
                                          on a #[bounded_stack]/#[wcet] gap
                                          (pass --allow-partial-safety-coverage
                                          to publish anyway), builds a tarball,
                                          creates a GitHub Release in
                                          kosh-index, and appends a line to the
                                          sparse index. Requires the GitHub CLI
                                          (`gh`) to be installed and
                                          authenticated.

    add <name>[@<version>]                 Add a package from the Kosh registry.
                                          Fetches the best matching version,
                                          verifies SHA-256, downloads + extracts
                                          to vendor/<name>/, then updates
                                          vani.toml and rewrites vani.lock.
                                          Examples:
                                            vanic add mathlib
                                            vanic add mathlib@^1.0
                                            vanic add mathlib@1.2.3

    remove <name>                          Remove a dependency: deletes the
                                          [deps] entry from vani.toml, removes
                                          vendor/<name>/, and rewrites vani.lock.

    search [<query>]                       Search the Kosh registry for packages.
                                          Without a query: lists all packages.
                                          With a query: filters by name substring.
                                          Shows name, latest version, and count.

    update                                 Re-resolve all registry deps to their
                                          latest compatible version. Only updates
                                          deps whose path is ./vendor/<name>.
                                          Verifies SHA-256 checksums. Rewrites
                                          vani.toml and vani.lock on change.

    vendor [--manifest=<path>]              Copy each dep's source tree into
                                          vendor/<name>/ under the project root
                                          and write/update vani.lock. No network
                                          access; path-deps only.

MANIFEST (vani.toml):
    For run / build / check / emit / ir / ast / tokens, if
    no source file is given on the command line, the driver
    walks up from the current directory looking for a
    `vani.toml` manifest. When found, its `[package].entry`
    key supplies the source file. `vani.lock` is written
    (or updated) automatically whenever the manifest is
    newer than the lock. Full format:

        [package]
        name = \"my_project\"
        version = \"0.1.0\"           # optional semver
        entry = \"src/main.vani\"

        [deps]
        mathlib = { path = \"../math\" }
        utils   = { path = \"../utils\", version = \"^1.0\" }

GLOBAL OPTIONS:
    -h, --help        Show this message
    -V, --version     Show version
";

fn main() -> ExitCode {
    // Windows default stack is 1 MB; Linux/macOS default is 8 MB.
    // The compiler's recursive descent through large programs can exceed
    // 1 MB, so on Windows we run the real work on a 64 MB thread.
    #[cfg(target_os = "windows")]
    {
        let result = std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(run)
            .expect("failed to spawn worker thread")
            .join()
            .expect("worker thread panicked");
        return match result {
            Ok(code) => code,
            Err(message) => {
                eprintln!("{}", message);
                ExitCode::from(1)
            }
        };
    }
    #[cfg(not(target_os = "windows"))]
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{}", message);
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let mut args: Vec<String> = env::args().collect();

    // 2026-08-14: `--deny-warnings` -- treat any Severity::Warning
    // diagnostic as a build-failing error (CI-style strictness, akin
    // to rustc's `-D warnings` / gcc's `-Werror`). Recognized as a
    // global pre-scan (removed from `args` before any subcommand-
    // specific parser sees it) rather than threaded through every
    // individual arg-parsing function (`parse_run_args`,
    // `parse_build_args`, `parse_emit_args`, `check`'s own loop,
    // ...) -- matches this codebase's existing convention for
    // similar cross-cutting flags (`--no-verify` sets
    // `VANIC_NO_VERIFY`, `--smt-debug` sets `VANIC_SMT_DEBUG`) of
    // using an env var rather than a signature change reaching every
    // call site. Consulted by `compile_path_or_report` (the shared
    // choke point for build/run/emit) and the `check` command's own
    // warning-handling.
    if let Some(pos) = args.iter().position(|a| a == "--deny-warnings") {
        args.remove(pos);
        std::env::set_var("VANIC_DENY_WARNINGS", "1");
    }

    // Deprecation warning when invoked as `intentc` (legacy alias).
    // Only emit when stderr is an interactive terminal so that piped
    // usage (CI, scripts, integration tests) gets clean stderr.
    // The `intentc` [[bin]] entry will be removed at the v0.2.0
    // release boundary. See docs/decisions.md 2026-06-06 entry.
    if args
        .first()
        .and_then(|a| std::path::Path::new(a).file_stem())
        .and_then(|s| s.to_str())
        == Some("intentc")
    {
        use std::io::IsTerminal as _;
        if std::io::stderr().is_terminal() {
            eprintln!(
                "warning: `intentc` is deprecated and will be removed in v0.2.0. \
                 Use `vanic` instead."
            );
        }
    }

    if args.len() < 2 {
        return Err(HELP.to_string());
    }

    match args[1].as_str() {
        "-h" | "--help" => {
            println!("{}", HELP);
            Ok(ExitCode::SUCCESS)
        }
        "-V" | "--version" => {
            // Use argv[0] to report whichever name the user invoked
            // (`vanic` or the legacy `intentc`).
            let bin = std::path::Path::new(&args[0])
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "vanic".to_string());
            println!("{} {}", bin, env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        "coverage-gaps" => {
            // No file argument -- this enumerates HYPOTHESIS
            // fingerprints purely from the baked-in coverage
            // database (tools/gen_coverage_db.py's output), by
            // crossing every known (container-family, operation)
            // pair against every element shape ever seen anywhere
            // in the database. See src/coverage.rs's "Coverage GAP
            // enumeration" section doc comment for the full design
            // and its deliberate limitations (depth-1 only, many
            // candidates will be legitimately rejected by the
            // checker -- this is a list of things worth trying, not
            // a list of confirmed bugs).
            let mut json = false;
            for arg in args.iter().skip(2) {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unexpected argument '{}'", other)),
                }
            }
            let gaps = vani::coverage::enumerate_coverage_gaps();
            if json {
                let items: Vec<String> = gaps.iter().map(|fp| format!("{}", fp)).collect();
                println!(
                    "{{\"gap_count\":{},\"gaps\":{}}}",
                    items.len(),
                    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string()),
                );
            } else {
                for fp in &gaps {
                    println!("{}", fp);
                }
                eprintln!("{} candidate gap(s)", gaps.len());
            }
            Ok(ExitCode::SUCCESS)
        }
        "check" => {
            // Type-check one or more files. Paths may be files or
            // directories (the latter expand recursively to
            // `*.vani` descendants via `expand_intent_paths`).
            // Exit 1 if any file's check fails. For `--json`, all
            // diagnostics across all files are flattened into a
            // single `{"diagnostics": [...]}` object so the schema
            // matches the single-file form.
            let mut json = false;
            let mut big_o_mode: Option<vani::big_o::BigOMode> = None;
            let mut dump_fingerprints = false;
            let mut coverage = false;
            let mut emit_coverage_issue = false;
            let mut path_args: Vec<String> = Vec::new();
            for arg in args.iter().skip(2) {
                match arg.as_str() {
                    "--json" => json = true,
                    // Coverage-fingerprinting groundwork: print this
                    // program's `{shape}#{operation}` fingerprints
                    // (one per line, sorted) instead of the normal
                    // "ok: <file>" output. Feeds both manual
                    // inspection and `tools/gen_coverage_db.py`'s
                    // corpus walk. See `src/coverage.rs`'s module
                    // doc comment for the full design.
                    "--dump-fingerprints" => dump_fingerprints = true,
                    // Score this program's feature-combination
                    // coverage against the baked-in corpus database
                    // (tools/gen_coverage_db.py). See
                    // src/coverage.rs's module doc comment.
                    "--coverage" => coverage = true,
                    // Implies --coverage. If the score is below 100,
                    // draft (never file) a GitHub issue markdown body
                    // reporting the untested combinations, and print
                    // the exact `gh issue create` command to run it
                    // -- vanic never files anything on its own; the
                    // user is the gate.
                    "--emit-coverage-issue" => {
                        coverage = true;
                        emit_coverage_issue = true;
                    }
                    // User-direction item (2026-06-08): static
                    // Big-O annotation per fn. `--big-o` with no
                    // value defaults to Auto (annotate fns that
                    // aren't O(1)); `--big-o=force` annotates
                    // every fn; `--big-o=off` is no-op so users
                    // can override a config-file enable.
                    "--big-o" => big_o_mode = Some(vani::big_o::BigOMode::Auto),
                    s if s.starts_with("--big-o=") => {
                        let val = &s["--big-o=".len()..];
                        match vani::big_o::BigOMode::parse(val) {
                            Some(m) => big_o_mode = Some(m),
                            None => {
                                return Err(format!(
                                    "unknown --big-o mode '{}'; expected auto|force|off",
                                    val,
                                ));
                            }
                        }
                    }
                    "--no-verify" => {
                        // Same effect as VANIC_NO_VERIFY=1 (or the
                        // legacy INTENTC_NO_VERIFY=1) — sets the env
                        // var for the remainder of the process so
                        // the checker's gates fire.
                        std::env::set_var("VANIC_NO_VERIFY", "1");
                    }
                    "--smt-debug" => {
                        // Surface the existing VANIC_SMT_DEBUG=1
                        // (legacy: INTENTC_SMT_DEBUG=1) toggle as a
                        // CLI flag so users debugging a `prove`
                        // failure don't have to rediscover the env
                        // var. The verifier dumps each SMT query +
                        // z3 response to stderr.
                        std::env::set_var("VANIC_SMT_DEBUG", "1");
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("unexpected argument '{}'", other));
                    }
                    other => path_args.push(other.to_string()),
                }
            }
            if path_args.is_empty() {
                return Err(format!("'check' requires a path argument\n\n{}", HELP));
            }
            let files = expand_intent_paths(&path_args)?;
            if files.is_empty() {
                return Err("no .vani files to check".into());
            }

            let mut failed = 0usize;
            // For --json multi-file: accumulate every file's
            // FileMap entries (shifted into a global frame) and
            // every diagnostic (shifted by the same amount) into a
            // single combined map/diags pair, then emit one JSON
            // object at the end.
            let mut combined_map = vani::diagnostic::FileMap::new();
            let mut combined_diags: Vec<vani::diagnostic::Diagnostic> = Vec::new();

            let deny_warnings = std::env::var("VANIC_DENY_WARNINGS").is_ok();
            for file in &files {
                match vani::compile_path(file) {
                    Ok((mut checked, map)) => {
                        // `--deny-warnings`: any warning turns this
                        // file into a failure, same accounting as a
                        // real error (severities flipped to Error so
                        // the rendered label reads "error:").
                        if deny_warnings && !checked.warnings.is_empty() {
                            failed += 1;
                            for w in &mut checked.warnings {
                                w.severity = vani::diagnostic::Severity::Error;
                            }
                            if json {
                                let shift = combined_map.extend_with(&map);
                                for d in &checked.warnings {
                                    let mut shifted = d.clone();
                                    shifted.span = vani::span::Span::new(
                                        d.span.start + shift,
                                        d.span.end + shift,
                                    );
                                    shifted.related = d
                                        .related
                                        .iter()
                                        .map(|(s, note)| {
                                            (
                                                vani::span::Span::new(
                                                    s.start + shift,
                                                    s.end + shift,
                                                ),
                                                note.clone(),
                                            )
                                        })
                                        .collect();
                                    combined_diags.push(shifted);
                                }
                            } else if files.len() == 1 {
                                return Err(
                                    vani::diagnostic::format_diagnostics_with_files(
                                        &map,
                                        &checked.warnings,
                                    ),
                                );
                            } else {
                                eprintln!(
                                    "{}",
                                    vani::diagnostic::format_diagnostics_with_files(
                                        &map,
                                        &checked.warnings,
                                    )
                                );
                            }
                            continue;
                        }
                        if !json && files.len() > 1 {
                            println!("ok: {}", file.display());
                        }
                        // 2026-08-14: Severity::Warning diagnostics
                        // (e.g. a `to`/`downto` for-loop whose
                        // constant bounds contradict the keyword)
                        // don't fail `check`, but should still be
                        // visible -- print to stderr in text mode,
                        // fold into the combined diagnostics list
                        // (already severity-labeled) in --json mode.
                        if !checked.warnings.is_empty() {
                            if json {
                                let shift = combined_map.extend_with(&map);
                                for d in &checked.warnings {
                                    let mut shifted = d.clone();
                                    shifted.span = vani::span::Span::new(
                                        d.span.start + shift,
                                        d.span.end + shift,
                                    );
                                    shifted.related = d
                                        .related
                                        .iter()
                                        .map(|(s, note)| {
                                            (
                                                vani::span::Span::new(
                                                    s.start + shift,
                                                    s.end + shift,
                                                ),
                                                note.clone(),
                                            )
                                        })
                                        .collect();
                                    combined_diags.push(shifted);
                                }
                            } else {
                                eprint!(
                                    "{}",
                                    vani::diagnostic::format_diagnostics_with_files(
                                        &map,
                                        &checked.warnings,
                                    )
                                );
                            }
                        }
                        // User-direction item (2026-06-08):
                        // emit Big-O annotations for this
                        // file's fns when the flag is set.
                        // Auto mode skips O(1); force mode
                        // includes every fn; off mode is
                        // already filtered above.
                        if let Some(mode) = big_o_mode {
                            if mode != vani::big_o::BigOMode::Off {
                                let annotations = vani::big_o::annotate_program(
                                    &checked.ir, mode,
                                );
                                if !annotations.is_empty() && !json {
                                    if files.len() > 1 {
                                        println!("complexity ({}):", file.display());
                                    }
                                    for (name, complexity) in &annotations {
                                        println!("  fn {}: {}", name, complexity);
                                    }
                                }
                            }
                        }
                        if dump_fingerprints {
                            let fingerprints =
                                vani::coverage::extract_program_fingerprints(&checked.ir);
                            if files.len() > 1 {
                                println!("fingerprints ({}):", file.display());
                                for fp in &fingerprints {
                                    println!("  {}", fp);
                                }
                            } else {
                                for fp in &fingerprints {
                                    println!("{}", fp);
                                }
                            }
                        }
                        if coverage {
                            let report = vani::coverage::score_program(&checked.ir);
                            let prefix = if files.len() > 1 {
                                format!("coverage ({}): ", file.display())
                            } else {
                                "coverage: ".to_string()
                            };
                            println!(
                                "{}{}/100 ({}/{} known feature combinations, db {})",
                                prefix,
                                report.score,
                                report.known_count,
                                report.total_interesting,
                                if report.db_generated_utc.is_empty() {
                                    "unavailable".to_string()
                                } else {
                                    format!(
                                        "generated {} from {} file(s)",
                                        report.db_generated_utc, report.db_verified_clean_files
                                    )
                                },
                            );
                            if !report.unknown.is_empty() {
                                println!("  untested combinations:");
                                for fp in &report.unknown {
                                    println!("    {}", fp);
                                }
                            }
                            if emit_coverage_issue {
                                let source = std::fs::read_to_string(file)
                                    .unwrap_or_default();
                                let bin = std::path::Path::new(&args[0])
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "vanic".to_string());
                                let version = format!(
                                    "{} {}", bin, env!("CARGO_PKG_VERSION"),
                                );
                                match vani::coverage::draft_coverage_issue(
                                    &report, file, &source, &version,
                                ) {
                                    Some(body) => {
                                        let draft_path = file.with_extension(
                                            "coverage_issue.md",
                                        );
                                        if let Err(e) =
                                            std::fs::write(&draft_path, &body)
                                        {
                                            eprintln!(
                                                "warning: could not write {}: {}",
                                                draft_path.display(), e,
                                            );
                                        } else {
                                            println!(
                                                "  drafted: {} (nothing filed -- review it, then run:",
                                                draft_path.display(),
                                            );
                                            println!(
                                                "    gh issue create --repo <owner>/<repo> --title \"vanic coverage: {} untested combination(s) in {}\" --body-file {}",
                                                report.unknown.len(),
                                                file.display(),
                                                draft_path.display(),
                                            );
                                            println!("  -- only if you want to share it)");
                                        }
                                    }
                                    None => {
                                        println!("  score is 100 -- nothing to draft");
                                    }
                                }
                            }
                        }
                    }
                    Err((map, diagnostics)) => {
                        failed += 1;
                        if json {
                            let shift = combined_map.extend_with(&map);
                            for d in diagnostics {
                                let mut shifted = d.clone();
                                shifted.span = vani::span::Span::new(
                                    d.span.start + shift,
                                    d.span.end + shift,
                                );
                                shifted.related = d
                                    .related
                                    .iter()
                                    .map(|(s, note)| {
                                        (
                                            vani::span::Span::new(
                                                s.start + shift,
                                                s.end + shift,
                                            ),
                                            note.clone(),
                                        )
                                    })
                                    .collect();
                                combined_diags.push(shifted);
                            }
                        } else if files.len() == 1 {
                            return Err(
                                vani::diagnostic::format_diagnostics_with_files(
                                    &map,
                                    &diagnostics,
                                ),
                            );
                        } else {
                            eprintln!(
                                "{}",
                                vani::diagnostic::format_diagnostics_with_files(
                                    &map,
                                    &diagnostics,
                                )
                            );
                        }
                    }
                }
            }

            if json {
                print!(
                    "{}",
                    vani::diagnostic::format_diagnostics_json_with_files(
                        &combined_map,
                        &combined_diags,
                    )
                );
                // The single-file `{"diagnostics":[]}` success case
                // also flows through here — combined_map is empty
                // and the formatter emits the right empty object.
            } else if failed == 0 && !dump_fingerprints && !coverage {
                if files.len() == 1 {
                    println!("ok: {}", files[0].display());
                } else {
                    println!("ok: {} file(s)", files.len());
                }
            }
            if failed > 0 {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        "emit" | "emit-c" => {
            // `emit-c` is the legacy spelling kept for back-compat; the
            // new `emit` form takes an explicit `--backend=<c|llvm>` flag
            // so we can grow into LLVM (and beyond) without churning the
            // CLI. The legacy alias pins backend=c regardless of flags.
            let cmd_name = args[1].clone();
            let file = required_file(&args, 2, &cmd_name)?;
            // Pre-scan for --no-std and --target before parse_emit_args
            // (which handles the remaining positional flags).
            let emit_target: Option<String> = args[3..]
                .iter()
                .find_map(|a| a.strip_prefix("--target=").map(|t| t.to_string()));
            let no_std = args[3..].iter().any(|a| a == "--no-std")
                || args[3..].iter().any(|a| {
                    if let Some(t) = a.strip_prefix("--target=") {
                        t.contains("none") || t.contains("eabi") || t.contains("-elf")
                    } else {
                        false
                    }
                });
            // Filter out --no-std and --target= before parsing remaining flags.
            let filtered_args: Vec<String> = {
                let mut v = vec![args[0].clone(), args[1].clone(), args[2].clone()];
                v.extend(args[3..].iter().filter(|a| {
                    *a != "--no-std" && !a.starts_with("--target=")
                }).cloned());
                v
            };
            let (backend_kind, out, big_o_mode, stack_depth_entry, stack_depth_max) =
                parse_emit_args(&filtered_args, 3, &cmd_name)?;
            let checked = compile_path_or_report(&file)?;
            // PERFORMANCE (2026-10-11): gate on the stack-depth budget
            // using the IR already produced by `compile_path_or_report`
            // above, instead of a build script running `vanic
            // stack-depth` as a second, wholly separate process first
            // (paying the full lex+parse+typecheck(+SMT) cost twice for
            // the same file just to get this one report). Prints the
            // exact same text report the standalone `stack-depth`
            // subcommand does, and fails BEFORE any backend output is
            // produced below if the budget is exceeded -- matching the
            // net effect `set -euo pipefail` + a prior `stack-depth`
            // invocation already had.
            if let Some(max_bytes) = stack_depth_max {
                let report = vani::stack_depth::compute_stack_depths(
                    &checked.ir,
                    stack_depth_entry.as_deref(),
                );
                let (report_text, failure) =
                    vani::stack_depth::format_text(&report, Some(max_bytes));
                print!("{}", report_text);
                if failure {
                    return Err(format!(
                        "'{}' stack-depth budget exceeded (see report above)",
                        cmd_name
                    ));
                }
            }
            let body = match backend_kind {
                BackendKind::C => {
                    if no_std {
                        vani::backend_c::emit_c_no_std(&checked.ir)
                    } else {
                        emit_c_via_ssa(&checked.ir)
                    }
                }
                BackendKind::Llvm => with_target_triple(emit_llvm_via_ssa(&checked.ir), emit_target.as_deref()),
            };
            // User-direction item (2026-06-08): Big-O comment
            // block prepended to the emitted artifact when the
            // flag is set. C uses `//` comments; LLVM IR uses
            // `;` comments. Auto mode skips O(1) fns; force
            // includes everything. `off` is a no-op (no
            // comment block).
            let text = if let Some(mode) = big_o_mode {
                if mode == vani::big_o::BigOMode::Off {
                    body
                } else {
                    let annotations =
                        vani::big_o::annotate_program(&checked.ir, mode);
                    if annotations.is_empty() {
                        body
                    } else {
                        let comment_lead = match backend_kind {
                            BackendKind::C => "//",
                            BackendKind::Llvm => ";",
                        };
                        let mut header = String::new();
                        header.push_str(&format!(
                            "{} ─── Big-O complexity annotations ({:?} mode) ───\n",
                            comment_lead, mode,
                        ));
                        for (name, complexity) in &annotations {
                            header.push_str(&format!(
                                "{} {}: {}\n",
                                comment_lead, name, complexity,
                            ));
                        }
                        header.push_str(&format!(
                            "{} ────────────────────────────────────────────────\n\n",
                            comment_lead,
                        ));
                        header.push_str(&body);
                        header
                    }
                }
            } else {
                body
            };
            match out {
                Some(path) => fs::write(&path, text)
                    .map_err(|error| format!("failed to write '{}': {}", path.display(), error))?,
                None => print!("{}", text),
            }
            Ok(ExitCode::SUCCESS)
        }
        "run" => {
            let (file, flags) = required_file_at(&args, 2, "run")?;
            let (backend_kind, link_args, big_o_mode, target, qemu_machine) =
                parse_run_args(&flags, 0)?;
            match backend_kind {
                BackendKind::C => run_program(&file, &link_args, big_o_mode),
                BackendKind::Llvm => {
                    if !link_args.is_empty() {
                        return Err(
                            "--link-with / -l<name> require --backend=c \
                             (LLVM-JIT via lli auto-resolves libc/libm symbols \
                             from the host process; use `vanic build … \
                             --link-with …` for AOT linking with custom code)"
                                .to_string(),
                        );
                    }
                    if let Some(triple) = &target {
                        if is_bare_metal_triple(triple) {
                            if let Some(machine) = &qemu_machine {
                                // System-mode QEMU: build ELF then invoke
                                // qemu-system-<arch> -machine <board> -kernel <elf>.
                                return run_bare_metal_qemu_system(
                                    &file,
                                    big_o_mode,
                                    triple,
                                    machine,
                                );
                            }
                            return Err(format!(
                                "bare-metal target '{}' cannot run via LLVM-JIT.\n\
                                 Use `--qemu-machine=<board>` to run via QEMU system-mode,\n\
                                 e.g.: vanic run {} --target={} --qemu-machine=lm3s6965evb\n\
                                 Or use `vanic build --target={} -o out.elf` to produce \
                                 an ELF for your board.",
                                triple, file.display(), triple, triple
                            ));
                        }
                        // Linux cross-targets: build an ELF and try QEMU user-mode.
                        return run_program_llvm_target(&file, big_o_mode, triple);
                    }
                    run_program_llvm(&file, big_o_mode)
                }
            }
        }
        "build" => {
            let (file, flags) = required_file_at(&args, 2, "build")?;
            let (out, link_args, target, cpu, sve) = parse_build_args(&flags, 0)?;
            build_program_llvm(&file, out.as_deref(), &link_args, target.as_deref(), cpu.as_deref(), sve.as_deref())
        }
        "tokens" => {
            // Debug subcommand: dump the token stream to stdout.
            // Useful for parser/lexer development — see a token's
            // source span and kind without running the full
            // pipeline.
            let file = required_file(&args, 2, "tokens")?;
            let source = fs::read_to_string(&file)
                .map_err(|error| format!("failed to read '{}': {}", file.display(), error))?;
            match vani::lexer::lex(&source) {
                Ok(tokens) => {
                    for tok in &tokens {
                        println!("{:>5}..{:<5} {:?}", tok.span.start, tok.span.end, tok.kind);
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(diag) => Err(vani::diagnostic::format_diagnostics(
                    file.to_str().unwrap_or("<input>"),
                    &source,
                    &[diag],
                )),
            }
        }
        "ast" => {
            // Debug subcommand: dump the parsed AST. Skips the
            // type checker — useful when you want to see what the
            // parser produced even if the checker would reject.
            let file = required_file(&args, 2, "ast")?;
            let source = fs::read_to_string(&file)
                .map_err(|error| format!("failed to read '{}': {}", file.display(), error))?;
            let tokens = vani::lexer::lex(&source).map_err(|diag| {
                vani::diagnostic::format_diagnostics(
                    file.to_str().unwrap_or("<input>"),
                    &source,
                    &[diag],
                )
            })?;
            let (program, diags) = vani::parser::parse(tokens);
            // Print whatever the parser produced, then surface any
            // parse diagnostics on stderr so partial parses are
            // still useful.
            println!("{:#?}", program);
            if !diags.is_empty() {
                eprintln!(
                    "{}",
                    vani::diagnostic::format_diagnostics(
                        file.to_str().unwrap_or("<input>"),
                        &source,
                        &diags
                    )
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        "ir" => {
            // Debug subcommand: run the full pipeline through the
            // type checker and dump the resulting TypedProgram.
            // Useful for checker / IR work — see what the backends
            // are actually about to lower.
            let file = required_file(&args, 2, "ir")?;
            let checked = compile_path_or_report(&file)?;
            println!("{:#?}", checked.ir);
            Ok(ExitCode::SUCCESS)
        }
        "stack-depth" => {
            // T1.3 of safety-standard arc: per-function frame
            // size estimates + max stack depth per entry-point.
            // Usage: vanic stack-depth <path>
            //          [--format=csv|json|text]
            //          [--max=<bytes>]
            //          [--entry=<fn>]
            // Fails (exit 1) if --max is set and any entry-point
            // exceeds it (or is unbounded).
            let mut format = "text";
            let mut max_bytes: Option<u64> = None;
            let mut entry: Option<String> = None;
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if let Some(value) = arg.strip_prefix("--max=") {
                    max_bytes = Some(value.parse::<u64>().map_err(|_| {
                        format!("--max=<bytes> expects a non-negative integer, got '{}'", value)
                    })?);
                } else if let Some(value) = arg.strip_prefix("--entry=") {
                    entry = Some(value.to_string());
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'stack-depth' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'stack-depth' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, _file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let report = vani::stack_depth::compute_stack_depths(
                &checked.ir,
                entry.as_deref(),
            );
            match format {
                "csv" => {
                    print!("{}", vani::stack_depth::format_csv(&report));
                    Ok(ExitCode::SUCCESS)
                }
                "json" => {
                    print!("{}", vani::stack_depth::format_json(&report));
                    Ok(ExitCode::SUCCESS)
                }
                _ => {
                    let (out, failure) =
                        vani::stack_depth::format_text(&report, max_bytes);
                    print!("{}", out);
                    if failure {
                        Ok(ExitCode::from(1))
                    } else {
                        Ok(ExitCode::SUCCESS)
                    }
                }
            }
        }
        "acyclicity" => {
            // T3.3 of the safety-standard alignment arc: prove the
            // program's call graph has no cycles (modulo
            // `#[bounded(N)]`-annotated members). Catches mutual
            // recursion that single-function checks would miss.
            //
            // Usage: vanic acyclicity <path> [--format=csv|json|text]
            // Exit 1 if any non-bounded cycle exists.
            let mut format = "text";
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'acyclicity' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'acyclicity' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, _file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let report = vani::acyclicity::check_acyclicity(&checked.ir);
            match format {
                "csv" => print!("{}", vani::acyclicity::format_csv(&report)),
                "json" => print!("{}", vani::acyclicity::format_json(&report)),
                _ => print!("{}", vani::acyclicity::format_text(&report)),
            }
            if report.has_violations() {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        "audit-pack" => {
            // Meta audit: run all six per-fact CLIs (deviations,
            // stack-depth, acyclicity, hashmap-usage, complexity,
            // safety-attrs) against the program and bundle their
            // outputs into a single Markdown report. The
            // reviewer-facing audit-pack deliverable.
            //
            // Usage: vanic audit-pack <path> [--out=<file>]
            //          [--max-stack=<bytes>] [--max-complexity=<N>]
            // Exit 1 if any hard-gate exceeds its bound.
            let mut out_path: Option<String> = None;
            let mut max_stack: Option<u64> = None;
            let mut max_complexity: Option<u64> = None;
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--out=") {
                    out_path = Some(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--max-stack=") {
                    max_stack = Some(value.parse::<u64>().map_err(|_| {
                        format!("--max-stack=<bytes> expects an integer, got '{}'", value)
                    })?);
                } else if let Some(value) = arg.strip_prefix("--max-complexity=") {
                    max_complexity = Some(value.parse::<u64>().map_err(|_| {
                        format!("--max-complexity=<N> expects an integer, got '{}'", value)
                    })?);
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'audit-pack' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'audit-pack' requires a path argument".to_string()
            })?;
            let path_buf = std::path::PathBuf::from(&path);
            let (checked, file_map) = vani::compile_path(&path_buf)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;

            // Compute every report up front so the summary
            // section at the top can reference the aggregate
            // numbers without re-running.
            let devs = vani::deviations::extract_deviations(&checked.ir, &file_map);
            let stack_report = vani::stack_depth::compute_stack_depths(&checked.ir, None);
            let (stack_text, stack_over) =
                vani::stack_depth::format_text(&stack_report, max_stack);
            let acyclicity_report = vani::acyclicity::check_acyclicity(&checked.ir);
            let pairs = vani::hashmap_bundle::collect_hashmap_pairs(&checked.ir);
            let complexity_report =
                vani::safety::compute_complexity_report(&checked.ir);
            let (complexity_text, complexity_over) =
                vani::safety::format_complexity_text(&complexity_report, max_complexity);
            let safety_report =
                vani::safety::compute_safety_attrs_report(&checked.ir);

            // Summary aggregates for the at-a-glance table.
            let max_complexity_score: u64 = complexity_report
                .iter().map(|r| r.score).max().unwrap_or(0);
            let max_stack_bytes: Option<u64> = stack_report
                .entries.iter().filter_map(|e| e.max_depth_bytes).max();
            let any_unbounded_stack = stack_report
                .entries.iter().any(|e| e.max_depth_bytes.is_none());
            let acyclicity_violations = acyclicity_report
                .cycles.iter().filter(|c| !c.all_bounded).count();
            let tagged_fns = safety_report.iter().filter(|r| {
                r.safety_standard.is_some() || r.no_heap || r.no_float
                    || r.no_recursion || r.interrupt || r.deterministic_timing
                    || r.bounded_stack_bytes.is_some() || r.wcet_cycles.is_some()
                    || r.bounded_recursion.is_some() || r.is_pure
            }).count();

            let mut md = String::new();
            md.push_str(&format!("# Audit pack: `{}`\n\n", path));
            md.push_str("Generated by `vanic audit-pack`. At-a-glance summary followed by six per-fact reports.\n\n");

            // Summary table at the top.
            md.push_str("## Summary\n\n");
            md.push_str("| Metric | Value |\n");
            md.push_str("|---|---|\n");
            md.push_str(&format!("| Unsafe deviations | {} |\n", devs.len()));
            md.push_str(&format!(
                "| Max stack depth (bytes) | {} |\n",
                if any_unbounded_stack {
                    "UNBOUNDED".to_string()
                } else {
                    max_stack_bytes.map(|b| b.to_string()).unwrap_or_else(|| "0".to_string())
                }
            ));
            md.push_str(&format!(
                "| Call-graph cycles | {} ({} violation{}) |\n",
                acyclicity_report.cycles.len(),
                acyclicity_violations,
                if acyclicity_violations == 1 { "" } else { "s" },
            ));
            md.push_str(&format!("| HashMap<K, V> shapes | {} |\n", pairs.len()));
            md.push_str(&format!("| Max complexity (McCabe) | {} |\n", max_complexity_score));
            md.push_str(&format!(
                "| Functions with safety annotations | {} of {} |\n",
                tagged_fns,
                safety_report.len(),
            ));
            md.push_str("\n");

            md.push_str("## Deviations (`unsafe(reason = \"…\")` blocks)\n\n```\n");
            md.push_str(&vani::deviations::format_text(&devs));
            md.push_str("```\n\n");

            md.push_str("## Stack-depth\n\n```\n");
            md.push_str(&stack_text);
            md.push_str("```\n\n");

            md.push_str("## Call-graph acyclicity\n\n```\n");
            md.push_str(&vani::acyclicity::format_text(&acyclicity_report));
            md.push_str("```\n\n");

            md.push_str("## HashMap<K, V> instantiations\n\n```\n");
            md.push_str(&vani::hashmap_bundle::format_text(&pairs));
            md.push_str("```\n\n");

            md.push_str("## Cyclomatic complexity (McCabe)\n\n```\n");
            md.push_str(&complexity_text);
            md.push_str("```\n\n");

            md.push_str("## Safety attributes\n\n```\n");
            md.push_str(&vani::safety::format_safety_attrs_text(&safety_report));
            md.push_str("```\n");

            match out_path {
                Some(p) => {
                    std::fs::write(&p, &md).map_err(|e| {
                        format!("audit-pack: failed to write {}: {}", p, e)
                    })?;
                }
                None => print!("{}", md),
            }

            let any_violation = acyclicity_report.has_violations()
                || (max_stack.is_some() && stack_over)
                || (max_complexity.is_some() && complexity_over);
            if any_violation {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        "safety-attrs" => {
            // Cross-tier follow-up to the safety-standard arc:
            // per-function listing of all safety annotations.
            // Compliance reviewers can use this as the entry-
            // point audit document — every fn's tag set
            // (composite + primitives + budgets) in a single
            // machine-readable view, instead of grepping source.
            //
            // Usage: vanic safety-attrs <path> [--format=text|json|csv]
            let mut format = "text";
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'safety-attrs' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'safety-attrs' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, _file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let report = vani::safety::compute_safety_attrs_report(&checked.ir);
            match format {
                "csv" => print!("{}", vani::safety::format_safety_attrs_csv(&report)),
                "json" => print!("{}", vani::safety::format_safety_attrs_json(&report)),
                _ => print!("{}", vani::safety::format_safety_attrs_text(&report)),
            }
            Ok(ExitCode::SUCCESS)
        }
        "audit-safety" => {
            // MAINT-1 follow-up (2026-07-21): verify #[bounded_stack]/
            // #[wcet] coverage is complete wherever a function is
            // actually eligible for it (not "100% attribute presence" --
            // see safety::audit_safety_coverage's doc comment for the
            // eligibility rules). This is what `vanic publish` runs
            // before building the tarball; also usable standalone.
            //
            // Usage: vanic audit-safety <path> [--format=text|json]
            let mut format = "text";
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose json | text",
                                other
                            ));
                        }
                    };
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'audit-safety' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'audit-safety' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            // Library mode (no `fn main()` required): most audit targets
            // are kosh packages whose entry is `src/lib.vani`, but this
            // also accepts an ordinary program with `main()` fine -- the
            // only difference from `compile_path` is that a missing main
            // isn't an error.
            let (checked, file_map) = vani::compile_library_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let report = vani::safety::audit_safety_coverage(&checked.ir, Some(&file_map));
            let passed = report.passed();
            match format {
                "json" => print!("{}", vani::safety::format_coverage_json(&report, &file_map)),
                _ => print!("{}", vani::safety::format_coverage_text(&report, &file_map)),
            }
            if passed {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::from(1))
            }
        }
        "complexity" => {
            // T2.4 follow-up: surface McCabe cyclomatic complexity
            // per function as an audit artifact. The same
            // counter that the `enforce_complexity` checker pass
            // uses (when opted in via env vars) is now also
            // queryable standalone via the CLI. Useful for MISRA /
            // ISO 26262 / DO-178C reviews against complexity
            // ceilings.
            //
            // Usage: vanic complexity <path>
            //          [--max=<N>] [--format=csv|json|text]
            // With --max, exits 1 if any fn's score exceeds N.
            let mut format = "text";
            let mut max_score: Option<u64> = None;
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if let Some(value) = arg.strip_prefix("--max=") {
                    max_score = Some(value.parse::<u64>().map_err(|_| {
                        format!("--max=<N> expects a non-negative integer, got '{}'", value)
                    })?);
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'complexity' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'complexity' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, _file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let report = vani::safety::compute_complexity_report(&checked.ir);
            match format {
                "csv" => {
                    print!("{}", vani::safety::format_complexity_csv(&report));
                    Ok(ExitCode::SUCCESS)
                }
                "json" => {
                    print!("{}", vani::safety::format_complexity_json(&report));
                    Ok(ExitCode::SUCCESS)
                }
                _ => {
                    let (out, any_over) =
                        vani::safety::format_complexity_text(&report, max_score);
                    print!("{}", out);
                    if any_over && max_score.is_some() {
                        Ok(ExitCode::from(1))
                    } else {
                        Ok(ExitCode::SUCCESS)
                    }
                }
            }
        }
        "hashmap-usage" => {
            // ARC 1.3 follow-up: surface every HashMap<K, V> pair
            // appearing in the typed program as an audit artifact.
            // Each row carries the K type, V type, and mangled tag
            // used by the per-(K, V) bundle emitters in ARC 1.4/1.5.
            // Useful for embedded teams reviewing HashMap shapes
            // before sign-off, and for compilers shipping
            // per-(K, V) bundle emission to inspect what shapes a
            // program actually uses.
            //
            // Usage: vanic hashmap-usage <path> [--format=csv|json|text]
            let mut format = "text";
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'hashmap-usage' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'hashmap-usage' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, _file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let pairs = vani::hashmap_bundle::collect_hashmap_pairs(&checked.ir);
            match format {
                "csv" => print!("{}", vani::hashmap_bundle::format_csv(&pairs)),
                "json" => print!("{}", vani::hashmap_bundle::format_json(&pairs)),
                _ => print!("{}", vani::hashmap_bundle::format_text(&pairs)),
            }
            Ok(ExitCode::SUCCESS)
        }
        "coverage" => {
            // S-23: MC/DC (Modified Condition/Decision Coverage) map.
            // DO-178C Level A requires that every boolean condition in
            // every decision independently affects the outcome. This
            // subcommand produces the static coverage map — the list of
            // all condition points a test suite must exercise.
            //
            // Usage: vanic coverage <path> [--format=text|json|csv]
            //                             [--out=<file>]
            //
            // The map is consumed by CI tooling alongside runtime hit
            // data collected by `--instrument-mcdc` (backend
            // instrumentation is a future sprint; this provides the
            // static point list).
            let mut format = "text";
            let mut out_path: Option<String> = None;
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if let Some(value) = arg.strip_prefix("--out=") {
                    out_path = Some(value.to_string());
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'coverage' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'coverage' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let points = vani::safety::compute_mcdc_map(&checked.ir);
            let output = match format {
                "csv" => vani::safety::format_mcdc_csv(&points, &file_map),
                "json" => vani::safety::format_mcdc_json(&points, &file_map),
                _ => vani::safety::format_mcdc_text(&points, &file_map),
            };
            match out_path {
                Some(p) => {
                    fs::write(&p, &output).map_err(|e| {
                        format!("failed to write '{}': {}", p, e)
                    })?;
                }
                None => print!("{}", output),
            }
            Ok(ExitCode::SUCCESS)
        }
        "deviations" => {
            // T1.1 of the safety-standard alignment arc: extract
            // every `unsafe(reason = "…")` block as a structured
            // deviation record. The artifact reviewers need for
            // ASIL-D / DO-178C / IEC 62304 / MISRA sign-off.
            //
            // Usage: vanic deviations <path> [--format=csv|json|text]
            //          [--out=<file>] [--strict]
            // --strict: exit 1 if any deviation's prefix is "other"
            //   (i.e. the reason string doesn't start with a recognised
            //   prefix like MMIO/FFI/DMA/transmute/vendor-SDK). Under
            //   ASIL-D / DO-178C, every deviation must have a
            //   reviewable reason category; "other" indicates the
            //   author skipped the convention.
            // Defaults: --format=text, --out=stdout.
            let mut format = "text";
            let mut out_path: Option<String> = None;
            let mut strict = false;
            let mut path_arg: Option<String> = None;
            let mut idx = 2;
            while idx < args.len() {
                let arg = &args[idx];
                if let Some(value) = arg.strip_prefix("--format=") {
                    format = match value {
                        "csv" => "csv",
                        "json" => "json",
                        "text" => "text",
                        other => {
                            return Err(format!(
                                "unsupported --format='{}'; choose csv | json | text",
                                other
                            ));
                        }
                    };
                } else if let Some(value) = arg.strip_prefix("--out=") {
                    out_path = Some(value.to_string());
                } else if arg == "--strict" {
                    strict = true;
                } else if arg.starts_with('-') {
                    return Err(format!("unexpected argument '{}'", arg));
                } else if path_arg.is_none() {
                    path_arg = Some(arg.clone());
                } else {
                    return Err("'deviations' takes one path argument".into());
                }
                idx += 1;
            }
            let path = path_arg.ok_or_else(|| {
                "'deviations' requires a path argument".to_string()
            })?;
            let path = std::path::PathBuf::from(path);
            let (checked, file_map) = vani::compile_path(&path)
                .map_err(|(map, diagnostics)| {
                    vani::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
                })?;
            let deviations = vani::deviations::extract_deviations(
                &checked.ir,
                &file_map,
            );
            let output = match format {
                "csv" => vani::deviations::format_csv(&deviations),
                "json" => vani::deviations::format_json(&deviations),
                _ => vani::deviations::format_text(&deviations),
            };
            match out_path {
                Some(p) => {
                    fs::write(&p, &output).map_err(|e| {
                        format!("failed to write '{}': {}", p, e)
                    })?;
                }
                None => print!("{}", output),
            }
            // --strict: fail if any deviation lacks a recognised prefix.
            if strict {
                let uncategorised: Vec<_> = deviations
                    .iter()
                    .filter(|d| d.prefix == "other")
                    .collect();
                if !uncategorised.is_empty() {
                    eprintln!(
                        "deviations --strict: {} deviation{} with unrecognised prefix \
                         (prefix = \"other\") — add a recognised prefix \
                         (MMIO / FFI / DMA / transmute / vendor-SDK) to the \
                         reason string",
                        uncategorised.len(),
                        if uncategorised.len() == 1 { "" } else { "s" }
                    );
                    return Ok(ExitCode::from(1));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        "test" => {
            // Treat each path as a self-contained test case: compile +
            // run it through the LLVM backend, capturing stdout/stderr.
            // A test "passes" iff the program exits 0 (i.e. no `assert`
            // fired, no runtime guard tripped, no proof obligation
            // remained unsatisfied at runtime). Output per file plus a
            // summary line; exit 1 if any failed. A directory arg
            // expands to every `*.vani` descendant, recursively
            // (see `walk_intent_files`). A file with no top-level
            // `fn main` and at least one `#[test]` fn runs in
            // harness mode instead (see `detect_harness_test_fns`).
            // Test-fw Phase E (2026-08-14): no explicit path arg is
            // also allowed now -- see the `path_args.is_empty()`
            // manifest fallback below, mirroring `cargo test`'s own
            // "just works" behavior inside a project root. The old
            // hard `args.len() < 3` gate would have rejected that
            // before the flag loop even ran, so it's removed here;
            // the real "nothing to test" check now happens after
            // path expansion (still an error either way, just a
            // later one with a message that mentions the manifest
            // fallback).
            // Split flags from path args. Supported: --smt-debug,
            // --json, --filter=<substring>. The JSON form is
            // machine-readable for CI; a single object on stdout, no
            // per-file lines. --filter (Test-fw Phase B, 2026-08-14)
            // matches `cargo test <substring>`'s own default filter
            // semantics: a plain substring match against each test's
            // `path::name` label (harness mode) or the bare file path
            // (legacy mode), not a glob/regex.
            let mut path_args: Vec<String> = Vec::new();
            let mut json = false;
            let mut filter: Option<String> = None;
            let mut test_threads: Option<usize> = None;
            for arg in args.iter().skip(2) {
                match arg.as_str() {
                    "--smt-debug" => {
                        std::env::set_var("VANIC_SMT_DEBUG", "1");
                    }
                    "--json" => json = true,
                    other if other.starts_with("--filter=") => {
                        filter = Some(other["--filter=".len()..].to_string());
                    }
                    other if other.starts_with("--test-threads=") => {
                        let raw = &other["--test-threads=".len()..];
                        let n: usize = raw.parse().map_err(|_| {
                            format!(
                                "--test-threads expects a positive integer, got '{}'",
                                raw
                            )
                        })?;
                        if n == 0 {
                            return Err("--test-threads must be at least 1".to_string());
                        }
                        test_threads = Some(n);
                    }
                    other if other.starts_with('-') => {
                        return Err(format!(
                            "unknown flag for 'test': '{}' (expected --smt-debug, --json, --filter=<substring>, --test-threads=<N>)",
                            other
                        ));
                    }
                    other => path_args.push(other.to_string()),
                }
            }
            // Test-fw Phase E (2026-08-14): `vanic test` with no path
            // args at all defaults to the enclosing Kosh package root
            // (the same `vani.toml` `find_manifest`/`load_manifest`
            // already used by `vanic publish`/`add`/etc.), recursing
            // over the whole package the same way an explicit
            // directory arg would (via the existing
            // `walk_intent_files`/`expand_intent_paths`, unchanged --
            // note this does NOT specially exclude `vendor/`, matching
            // every other recursive command in this CLI, none of
            // which filter vendored deps out either; only dot-
            // directories are skipped). `detect_harness_test_fns` only
            // ever picks up genuine `#[test]`-containing, main-less
            // files, so this is safe even if a dependency happens to
            // ship one.
            if path_args.is_empty() {
                let cwd = std::env::current_dir()
                    .map_err(|e| format!("failed to read cwd: {}", e))?;
                let manifest_path = vani::manifest::find_manifest(&cwd).ok_or_else(|| {
                    "test requires at least one source file, or a vani.toml \
                     manifest in the current directory or a parent (found \
                     neither)\n\n"
                        .to_string()
                        + HELP
                })?;
                let manifest = vani::manifest::load_manifest(&manifest_path)
                    .map_err(|e| format!("failed to load '{}': {:?}", manifest_path.display(), e))?;
                path_args.push(manifest.root_dir.display().to_string());
            }
            let files = expand_intent_paths(&path_args)?;
            if files.is_empty() {
                return Err("no .vani files to test".into());
            }

            // Test-fw Phase D (2026-08-14): each test already runs in
            // its own isolated OS process (see run_test_function/
            // run_program_llvm_capture) -- the sequential `for` loop
            // this replaced left that isolation on the table, one
            // process at a time. Three-pass design instead of just
            // parallelizing the loop in place: (1) sequentially
            // decide, per file, harness-vs-legacy-vs-skipped (cheap,
            // no compiling) and flatten every actual unit of work
            // (one harness test, or one legacy file) into one global
            // queue; (2) run that queue through a bounded worker pool
            // (`--test-threads`, default = available parallelism),
            // each worker pulling the next queue index and sending its
            // (elapsed, result) back over a channel; (3) walk the
            // files in their ORIGINAL order and print EXACTLY the same
            // per-file/per-test lines the old sequential version did,
            // just reading pre-computed results instead of computing
            // them inline. This keeps output byte-for-byte identical
            // in structure/order to before (every existing e2e test
            // that string-matches this output keeps working
            // unchanged) while the actual compiling+running happens
            // concurrently -- completion order across tests is
            // nondeterministic (matches `cargo test`'s own default
            // behavior) but each PRINTED line is still grouped and
            // ordered by file exactly as before, since printing is a
            // separate, sequential pass over the pre-computed results.
            enum FileTestPlan {
                Harness(Vec<HarnessTestFn>),
                Legacy,
                Skip,
            }
            let mut plans: Vec<FileTestPlan> = Vec::with_capacity(files.len());
            for path in &files {
                let (harness_fns_all, has_main) = detect_harness_test_fns_and_main(path);
                let mut harness_fns = harness_fns_all.clone();
                if let Some(f) = &filter {
                    harness_fns.retain(|t| {
                        format!("{}::{}", path.display(), t.name).contains(f.as_str())
                    });
                }
                if !harness_fns_all.is_empty() && harness_fns.is_empty() {
                    // Had #[test] fns, but --filter matched none of
                    // them -- skip the file entirely (no output).
                    plans.push(FileTestPlan::Skip);
                } else if !harness_fns.is_empty() {
                    plans.push(FileTestPlan::Harness(harness_fns));
                } else if !has_main {
                    // BUG-226: neither `#[test]` fns nor `fn main` --
                    // an ordinary library/module file (e.g. a Kosh
                    // package's `src/lib.vani`, or any `use`d module
                    // with no entry point of its own), not a test in
                    // either sense. Used to fall through to Legacy
                    // mode below, which requires `fn main` and so
                    // always failed with "program must define fn
                    // main() -> i64" -- a false positive on every
                    // bare `vanic test` run over a package/directory
                    // that contains any non-runnable module file.
                    plans.push(FileTestPlan::Skip);
                } else if filter
                    .as_ref()
                    .is_some_and(|f| !path.display().to_string().contains(f.as_str()))
                {
                    plans.push(FileTestPlan::Skip);
                } else {
                    plans.push(FileTestPlan::Legacy);
                }
            }

            enum WorkUnit {
                Harness(usize, String),
                Legacy(usize),
            }
            let mut queue: Vec<WorkUnit> = Vec::new();
            for (i, plan) in plans.iter().enumerate() {
                match plan {
                    FileTestPlan::Harness(fns) => {
                        for t in fns {
                            queue.push(WorkUnit::Harness(i, t.name.clone()));
                        }
                    }
                    FileTestPlan::Legacy => queue.push(WorkUnit::Legacy(i)),
                    FileTestPlan::Skip => {}
                }
            }

            type ExecResult = (u128, Result<(i32, String, String), String>);
            let mut exec_results: Vec<Option<ExecResult>> =
                (0..queue.len()).map(|_| None).collect();
            if !queue.is_empty() {
                let n_threads = test_threads
                    .unwrap_or_else(|| {
                        std::thread::available_parallelism()
                            .map(|n| n.get())
                            .unwrap_or(1)
                    })
                    .min(queue.len())
                    .max(1);
                let queue_arc = std::sync::Arc::new(queue);
                let files_arc = std::sync::Arc::new(files.clone());
                let next_idx = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
                let (tx, rx) = std::sync::mpsc::channel::<(usize, ExecResult)>();
                let mut handles = Vec::with_capacity(n_threads);
                for _ in 0..n_threads {
                    let queue_arc = std::sync::Arc::clone(&queue_arc);
                    let files_arc = std::sync::Arc::clone(&files_arc);
                    let next_idx = std::sync::Arc::clone(&next_idx);
                    let tx = tx.clone();
                    handles.push(std::thread::spawn(move || loop {
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if idx >= queue_arc.len() {
                            break;
                        }
                        let start = std::time::Instant::now();
                        let result = match &queue_arc[idx] {
                            WorkUnit::Harness(file_idx, name) => {
                                run_test_function(&files_arc[*file_idx], name)
                            }
                            WorkUnit::Legacy(file_idx) => {
                                run_program_llvm_capture(&files_arc[*file_idx])
                            }
                        };
                        let elapsed = start.elapsed().as_millis();
                        if tx.send((idx, (elapsed, result))).is_err() {
                            break;
                        }
                    }));
                }
                drop(tx);
                for (idx, result) in rx {
                    exec_results[idx] = Some(result);
                }
                for h in handles {
                    let _ = h.join();
                }
            }

            let mut passed = 0usize;
            let mut failed = 0usize;
            // For --json mode we collect per-file outcomes and emit
            // one object at the end. Each result records ok-ness,
            // elapsed ms, and (for failures) the exit code + a
            // brief reason. We deliberately do NOT include
            // stdout/stderr in the JSON to keep the payload small —
            // the human-readable form prints them on FAILED.
            let mut json_results: Vec<String> = Vec::new();
            let mut next_result = exec_results.into_iter();
            for (i, path) in files.iter().enumerate() {
                match &plans[i] {
                    FileTestPlan::Skip => continue,
                    FileTestPlan::Harness(harness_fns) => {
                        if !json {
                            println!(
                                "running {} test{} ({})",
                                harness_fns.len(),
                                if harness_fns.len() == 1 { "" } else { "s" },
                                path.display()
                            );
                        }
                        let mut file_passed = 0usize;
                        let mut file_failed = 0usize;
                        for t in harness_fns {
                            let name = &t.name;
                            let (elapsed, result) = next_result
                                .next()
                                .flatten()
                                .expect("exec_results must have one entry per queued work unit");
                            let label_json =
                                json_escape(&format!("{}::{}", path.display(), name));
                            // Test-fw Phase C: `#[should_panic]` inverts
                            // the exit-0-vs-not rule for this one test --
                            // any non-zero exit counts as PASS (mirrors
                            // Rust's own "any panic counts" semantics), a
                            // clean exit 0 is a FAILED "did not panic as
                            // expected". A compile error is still always
                            // a failure regardless of should_panic -- a
                            // broken test isn't "panicking as expected".
                            match result {
                                Ok((0, _, _)) if t.should_panic => {
                                    if !json {
                                        println!(
                                            "test {} ... FAILED (did not panic as expected, {} ms)",
                                            name, elapsed
                                        );
                                    }
                                    json_results.push(format!(
                                        "{{\"path\":\"{}\",\"ok\":false,\"ms\":{},\"reason\":\"did_not_panic\"}}",
                                        label_json, elapsed
                                    ));
                                    failed += 1;
                                    file_failed += 1;
                                }
                                Ok((0, _, _)) => {
                                    if !json {
                                        println!("test {} ... ok", name);
                                    }
                                    json_results.push(format!(
                                        "{{\"path\":\"{}\",\"ok\":true,\"ms\":{}}}",
                                        label_json, elapsed
                                    ));
                                    passed += 1;
                                    file_passed += 1;
                                }
                                Ok((_, _, _)) if t.should_panic => {
                                    if !json {
                                        println!("test {} ... ok (panicked as expected, {} ms)", name, elapsed);
                                    }
                                    json_results.push(format!(
                                        "{{\"path\":\"{}\",\"ok\":true,\"ms\":{}}}",
                                        label_json, elapsed
                                    ));
                                    passed += 1;
                                    file_passed += 1;
                                }
                                Ok((code, stdout, stderr)) => {
                                    if !json {
                                        println!(
                                            "test {} ... FAILED (exit {}, {} ms)",
                                            name, code, elapsed
                                        );
                                        if !stdout.is_empty() {
                                            eprintln!("--- stdout ---\n{}", stdout);
                                        }
                                        let stderr = trim_lli_backtrace(&stderr);
                                        if !stderr.is_empty() {
                                            eprintln!("--- stderr ---\n{}", stderr);
                                        }
                                    }
                                    json_results.push(format!(
                                        "{{\"path\":\"{}\",\"ok\":false,\"ms\":{},\"exit\":{},\"reason\":\"runtime\"}}",
                                        label_json, elapsed, code
                                    ));
                                    failed += 1;
                                    file_failed += 1;
                                }
                                Err(msg) => {
                                    if !json {
                                        println!("test {} ... FAILED (compile, {} ms)", name, elapsed);
                                        eprintln!("{}", msg);
                                    }
                                    json_results.push(format!(
                                        "{{\"path\":\"{}\",\"ok\":false,\"ms\":{},\"reason\":\"compile\"}}",
                                        label_json, elapsed
                                    ));
                                    failed += 1;
                                    file_failed += 1;
                                }
                            }
                        }
                        if !json {
                            println!();
                            println!(
                                "test result: {}. {} passed; {} failed",
                                if file_failed == 0 { "ok" } else { "FAILED" },
                                file_passed,
                                file_failed
                            );
                        }
                    }
                    FileTestPlan::Legacy => {
                        let (elapsed, result) = next_result
                            .next()
                            .flatten()
                            .expect("exec_results must have one entry per queued work unit");
                        let path_str = json_escape(&path.display().to_string());
                        match result {
                            Ok((0, _, _)) => {
                                if !json {
                                    println!("{}: ok ({} ms)", path.display(), elapsed);
                                }
                                json_results.push(format!(
                                    "{{\"path\":\"{}\",\"ok\":true,\"ms\":{}}}",
                                    path_str, elapsed
                                ));
                                passed += 1;
                            }
                            Ok((code, stdout, stderr)) => {
                                if !json {
                                    println!(
                                        "{}: FAILED (exit {}, {} ms)",
                                        path.display(),
                                        code,
                                        elapsed
                                    );
                                    if !stdout.is_empty() {
                                        eprintln!("--- stdout ---\n{}", stdout);
                                    }
                                    let stderr = trim_lli_backtrace(&stderr);
                                    if !stderr.is_empty() {
                                        eprintln!("--- stderr ---\n{}", stderr);
                                    }
                                }
                                json_results.push(format!(
                                    "{{\"path\":\"{}\",\"ok\":false,\"ms\":{},\"exit\":{},\"reason\":\"runtime\"}}",
                                    path_str, elapsed, code
                                ));
                                failed += 1;
                            }
                            Err(msg) => {
                                if !json {
                                    println!("{}: FAILED (compile, {} ms)", path.display(), elapsed);
                                    eprintln!("{}", msg);
                                }
                                json_results.push(format!(
                                    "{{\"path\":\"{}\",\"ok\":false,\"ms\":{},\"reason\":\"compile\"}}",
                                    path_str, elapsed
                                ));
                                failed += 1;
                            }
                        }
                    }
                }
            }
            if json {
                println!(
                    "{{\"results\":[{}],\"summary\":{{\"passed\":{},\"failed\":{}}}}}",
                    json_results.join(","),
                    passed,
                    failed
                );
            } else {
                println!();
                println!("{} passed; {} failed", passed, failed);
            }
            if failed > 0 {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        "fmt" => {
            // Pretty-print canonical source. `// …` comments are
            // preserved (best-effort: trailing same-line comments
            // are promoted to leading; blank lines between comment
            // groups are not preserved in v1).
            //
            // Modes (mutually exclusive):
            //   default:     print formatted source to stdout
            //                (single-file only)
            //   --check:     exit 1 (silent) if any file is not
            //                already canonical; useful for CI
            //   --in-place:  overwrite each file with canonical
            //                source
            //
            // Path args may be files or directories. Directories
            // expand to their `*.vani` children (non-recursive)
            // via the same helper used by `vanic test`.
            let mut check = false;
            let mut in_place = false;
            let mut path_args: Vec<String> = Vec::new();
            for arg in args.iter().skip(2) {
                match arg.as_str() {
                    "--check" => check = true,
                    "--in-place" | "-i" => in_place = true,
                    other if other.starts_with('-') => {
                        return Err(format!(
                            "unknown flag for 'fmt': '{}' (expected --check or --in-place)",
                            other
                        ));
                    }
                    other => path_args.push(other.to_string()),
                }
            }
            if check && in_place {
                return Err("--check and --in-place are mutually exclusive".into());
            }
            if path_args.is_empty() {
                return Err(format!("'fmt' requires a path argument\n\n{}", HELP));
            }
            let files = expand_intent_paths(&path_args)?;
            if files.is_empty() {
                return Err("no .vani files to format".into());
            }
            if files.len() > 1 && !check && !in_place {
                return Err(
                    "multiple files require --check or --in-place \
                     (stdout mode is single-file only)"
                        .into(),
                );
            }

            let mut not_canonical = 0usize;
            for file in &files {
                let source = fs::read_to_string(file).map_err(|error| {
                    format!("failed to read '{}': {}", file.display(), error)
                })?;
                let tokens = vani::lexer::lex(&source).map_err(|diag| {
                    vani::diagnostic::format_diagnostics(
                        file.to_str().unwrap_or("<input>"),
                        &source,
                        &[diag],
                    )
                })?;
                let comments = vani::lexer::extract_comments(&source);
                let (program, diags) = vani::parser::parse(tokens);
                if !diags.is_empty() {
                    return Err(vani::diagnostic::format_diagnostics(
                        file.to_str().unwrap_or("<input>"),
                        &source,
                        &diags,
                    ));
                }
                let formatted = vani::format::format_program_with_comments(
                    &program, &source, &comments,
                );

                if check {
                    if formatted != source {
                        eprintln!("{}: not canonically formatted", file.display());
                        not_canonical += 1;
                    }
                } else if in_place {
                    // Only write if content actually changes — keeps
                    // mtime stable for files already canonical,
                    // making `vanic fmt --in-place examples/`
                    // safe to run repeatedly.
                    if formatted != source {
                        fs::write(file, &formatted).map_err(|e| {
                            format!("failed to write '{}': {}", file.display(), e)
                        })?;
                    }
                } else {
                    print!("{}", formatted);
                }
            }
            if check && not_canonical > 0 {
                Ok(ExitCode::from(1))
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        // vanic apply-publisher [--accept-agreement]
        "apply-publisher" => {
            let accept = args.iter().skip(2).any(|a| a == "--accept-agreement");
            vani::manifest::apply_publisher(vani::manifest::DEFAULT_REGISTRY, accept)?;
            Ok(ExitCode::SUCCESS)
        }

        // vanic registry-approve <username>  [operator only]
        "registry-approve" => {
            let username = args.get(2).ok_or_else(|| {
                "usage: vanic registry-approve <username>".to_string()
            })?;
            vani::manifest::registry_approve(vani::manifest::DEFAULT_REGISTRY, username)?;
            Ok(ExitCode::SUCCESS)
        }

        // vanic registry-blacklist <username> [--reason=<text>]  [operator only]
        "registry-blacklist" => {
            let username = args.get(2).ok_or_else(|| {
                "usage: vanic registry-blacklist <username> [--reason=<text>]".to_string()
            })?;
            let reason = args.iter().skip(3)
                .find_map(|a| a.strip_prefix("--reason="))
                .unwrap_or("policy violation");
            vani::manifest::registry_blacklist(
                vani::manifest::DEFAULT_REGISTRY,
                username,
                reason,
            )?;
            Ok(ExitCode::SUCCESS)
        }

        // vanic publish [--allow-partial-safety-coverage]
        // Build tarball, create GH Release in kosh-index, push NDJSON index line.
        // Runs `audit-safety` first and refuses to publish on a gap unless
        // --allow-partial-safety-coverage is passed (added with MAINT-1's
        // audit-safety gate, 2026-07-21).
        "publish" => {
            // 2026-12-25: --dry-run (run every gate, upload nothing) and
            // --skip-tests "<reason>" (tests cannot run here; the reason is
            // recorded in the release notes).
            let mut allow_partial_coverage = false;
            let mut dry_run = false;
            let mut skip_tests: Option<String> = None;
            let mut it = args.iter().skip(2);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--allow-partial-safety-coverage" => allow_partial_coverage = true,
                    "--dry-run" => dry_run = true,
                    "--skip-tests" => {
                        let r = it.next().ok_or("--skip-tests needs a reason, e.g. --skip-tests \"needs the CUDA SDK\"")?;
                        skip_tests = Some(r.clone());
                    }
                    other => return Err(format!("unexpected argument '{}'", other)),
                }
            }
            let cwd = std::env::current_dir()
                .map_err(|e| format!("failed to read cwd: {}", e))?;
            let manifest_path = vani::manifest::find_manifest(&cwd)
                .ok_or_else(|| {
                    "no vani.toml found in current directory or any parent".to_string()
                })?;
            let result = vani::manifest::publish_package(
                &manifest_path,
                allow_partial_coverage,
                skip_tests,
                dry_run,
                |msg| eprintln!("{}", msg),
            )?;
            eprintln!(
                "publish: {} v{} → {}",
                result.name, result.version, result.release_url
            );
            Ok(ExitCode::SUCCESS)
        }

        // vanic add <name>[@<version_constraint>]
        // Fetch a package from the Kosh registry, extract to vendor/,
        // update vani.toml + vani.lock.
        "add" => {
            if args.len() < 3 {
                return Err(
                    "usage: vanic add <name>[@<version>]\n\n\
                     Examples:\n  vanic add mathlib\n  vanic add mathlib@^1.0"
                        .to_string(),
                );
            }
            let pkg_arg = &args[2];
            let (pkg_name, version_constraint) = match pkg_arg.find('@') {
                Some(at) => (&pkg_arg[..at], Some(&pkg_arg[at + 1..])),
                None => (pkg_arg.as_str(), None),
            };
            let cwd = std::env::current_dir()
                .map_err(|e| format!("failed to read cwd: {}", e))?;
            let manifest_path = vani::manifest::find_manifest(&cwd)
                .ok_or_else(|| {
                    "no vani.toml found in current directory or any parent".to_string()
                })?;
            let result = vani::manifest::registry_add(
                &manifest_path,
                pkg_name,
                version_constraint,
                |msg| eprintln!("{}", msg),
            )?;
            eprintln!(
                "add: {} v{} → {}",
                result.name,
                result.version,
                result.vendor_path.display()
            );
            Ok(ExitCode::SUCCESS)
        }

        // vanic remove <name>
        // Remove a dep from vani.toml, delete vendor/<name>/, rewrite vani.lock.
        "remove" => {
            let pkg_name = args.get(2).ok_or_else(|| {
                "usage: vanic remove <name>".to_string()
            })?;
            let cwd = std::env::current_dir()
                .map_err(|e| format!("failed to read cwd: {}", e))?;
            let manifest_path = vani::manifest::find_manifest(&cwd).ok_or_else(|| {
                "no vani.toml found in current directory or any parent".to_string()
            })?;
            vani::manifest::registry_remove(&manifest_path, pkg_name, |msg| eprintln!("{}", msg))?;
            eprintln!("remove: {} removed from project", pkg_name);
            Ok(ExitCode::SUCCESS)
        }

        // vanic search [<query>]
        // Search the Kosh registry by name substring.
        "search" => {
            let query = args.get(2).map(String::as_str);
            eprintln!("  searching registry{}...", query.map(|q| format!(" for '{q}'")).unwrap_or_default());
            let results = vani::manifest::registry_search(
                vani::manifest::DEFAULT_REGISTRY,
                query,
            )?;
            if results.is_empty() {
                println!("no packages found{}", query.map(|q| format!(" matching '{q}'")).unwrap_or_default());
            } else {
                println!("{:<30} {:<12} {}", "NAME", "LATEST", "VERSIONS");
                for r in &results {
                    println!(
                        "{:<30} {:<12} {}",
                        r.name,
                        if r.latest_version.is_empty() { "-" } else { &r.latest_version },
                        r.version_count,
                    );
                }
                println!("\n{} package(s) found", results.len());
            }
            Ok(ExitCode::SUCCESS)
        }

        // vanic update
        // Re-resolve all registry deps to their latest compatible versions.
        "update" => {
            let cwd = std::env::current_dir()
                .map_err(|e| format!("failed to read cwd: {}", e))?;
            let manifest_path = vani::manifest::find_manifest(&cwd).ok_or_else(|| {
                "no vani.toml found in current directory or any parent".to_string()
            })?;
            let results = vani::manifest::registry_update(
                &manifest_path,
                |msg| eprintln!("{}", msg),
            )?;
            if results.is_empty() {
                eprintln!("update: no registry deps to update");
            } else {
                let updated: Vec<_> = results.iter().filter(|r| r.updated).collect();
                let up_to_date = results.len() - updated.len();
                for r in &updated {
                    eprintln!("  updated {} v{} → v{}", r.name, r.old_version, r.new_version);
                }
                eprintln!(
                    "update: {} updated, {} already up-to-date",
                    updated.len(), up_to_date
                );
            }
            Ok(ExitCode::SUCCESS)
        }

        // vanic vendor [--manifest=<path>]
        // Copy each dep's source tree into vendor/<name>/ and
        // write/update vani.lock.
        "vendor" => {
            let mut manifest_override: Option<PathBuf> = None;
            for arg in args.iter().skip(2) {
                if let Some(val) = arg.strip_prefix("--manifest=") {
                    manifest_override = Some(PathBuf::from(val));
                } else {
                    return Err(format!("unknown flag '{}'\n\nvanic vendor [--manifest=<path>]", arg));
                }
            }
            let manifest_path = if let Some(p) = manifest_override {
                p
            } else {
                let cwd = std::env::current_dir()
                    .map_err(|e| format!("failed to read cwd: {}", e))?;
                vani::manifest::find_manifest(&cwd)
                    .ok_or_else(|| "no vani.toml found in current directory or any parent".to_string())?
            };
            let manifest = vani::manifest::load_manifest(&manifest_path)
                .map_err(|e| e.to_string())?;
            if manifest.deps.is_empty() {
                eprintln!("nothing to vendor: [deps] is empty");
                return Ok(ExitCode::SUCCESS);
            }
            let vendored = vani::manifest::vendor_deps(&manifest)
                .map_err(|e| e.to_string())?;
            for (name, dest) in &vendored {
                eprintln!("  vendored {} -> {}", name, dest.display());
            }
            vani::manifest::write_lockfile(&manifest).map_err(|e| e.to_string())?;
            eprintln!(
                "vendor: {} package{} copied, vani.lock updated",
                vendored.len(),
                if vendored.len() == 1 { "" } else { "s" }
            );
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!("unknown command '{}'\n\n{}", other, HELP)),
    }
}

fn required_file(args: &[String], index: usize, command: &str) -> Result<PathBuf, String> {
    let (file, _flags) = required_file_at(args, index, command)?;
    Ok(file)
}

/// Like `required_file` but also returns the next arg index
/// to scan from. When a positional file is present at `index`
/// the next index is `index + 1`; when the file comes from
/// `vani.toml` (no positional consumed) the next index is
/// `index` itself so flag parsing sees every remaining arg.
/// Closure #280.
fn required_file_at(
    args: &[String],
    index: usize,
    command: &str,
) -> Result<(PathBuf, Vec<String>), String> {
    // Look for the first positional (non-flag) arg, skipping
    // flag pairs `-o PATH` / `--out PATH` / `--link-with PATH`
    // / `--backend=...` etc. Without this, `vanic build -o
    // out` with an implicit manifest entry would mis-read
    // `out` as the source path.
    //
    // BUG-42 (2026-07-29): this used to return just the index
    // AFTER the file and let the caller resume flag-parsing
    // from there — silently DROPPING every flag that appeared
    // BEFORE the file (`vanic run --backend=c file.vani`
    // defaulted to the LLVM backend with no error, because
    // `--backend=c` sat at an index flag-parsing never looked
    // at again). Found auditing the FFI tutorial's own examples,
    // which surfaced a real backend-selection discrepancy that
    // turned out to be this CLI bug, not a compiler bug. Now
    // returns every flag arg (both before and after the file,
    // file itself excluded, relative order preserved) so the
    // caller can parse the full set regardless of where the
    // file appeared on the command line.
    let mut idx = index;
    while let Some(arg) = args.get(idx) {
        if arg == "-o" || arg == "--out" || arg == "--link-with" {
            idx += 2;
            continue;
        }
        if arg.starts_with('-') {
            idx += 1;
            continue;
        }
        // Found the positional file at `idx`. Every other arg
        // (before AND after) is a flag for the caller to parse.
        let mut flags: Vec<String> = Vec::with_capacity(args.len().saturating_sub(1));
        flags.extend_from_slice(&args[index..idx]);
        flags.extend_from_slice(&args[idx + 1..]);
        return Ok((PathBuf::from(arg), flags));
    }
    // No positional — try manifest discovery. Every arg from
    // `index` onward is a flag (nothing was consumed for the
    // source).
    let cwd = std::env::current_dir()
        .map_err(|e| format!("failed to read cwd: {}", e))?;
    if let Some(manifest_path) = vani::manifest::find_manifest(&cwd) {
        let manifest = vani::manifest::load_manifest(&manifest_path)
            .map_err(|e| e.to_string())?;
        // Write vani.lock when absent or stale (manifest newer than lock).
        if vani::manifest::lockfile_is_stale(&manifest_path) {
            // Non-fatal: warn but don't abort the build.
            if let Err(e) = vani::manifest::write_lockfile(&manifest) {
                eprintln!("warning: could not write vani.lock: {}", e);
            }
        }
        return Ok((manifest.entry_path, args[index..].to_vec()));
    }
    Err(format!(
        "'{}' requires a source file argument (or a `vani.toml` \
         manifest with [package].entry in cwd / a parent directory)\n\n{}",
        command, HELP
    ))
}

#[derive(Clone, Copy, Debug)]
enum BackendKind {
    C,
    Llvm,
}

/// Parse `[--backend=<c|llvm>] [-o path | --out path]` for the
/// `emit` subcommand. The legacy `emit-c` alias forces backend=c
/// and rejects --backend to keep its semantics unambiguous.
// FFI follow-up: `vanic build` accepts extra inputs that flow
// straight to the system linker (`cc`). Two shapes:
//   --link-with PATH   add an object/source file (e.g. foo.o, foo.c).
//                      Repeatable. Useful for `extern "C" fn` whose
//                      implementation lives in a separately-compiled
//                      C/C++/Rust translation unit.
//   -l<name>           add a system library (e.g. -lm, -lcurl).
//                      Repeatable. Forwarded verbatim to cc.
// Both are appended after the vāṇी object file in the link line so
// usual link-order rules apply.
// Closure #274: `vanic run` accepts the same link flags as
// `vanic build` (only the C-backend path actually consumes
// them — LLVM-JIT runs through lli's host-symbol resolver and
// can't link extra translation units). Returning the same
// (backend, link_args) shape so the dispatch can validate the
// combination.
fn parse_run_args(
    args: &[String],
    from: usize,
) -> Result<
    (
        BackendKind,
        Vec<String>,
        Option<vani::big_o::BigOMode>,
        Option<String>,
        Option<String>,
    ),
    String,
> {
    let mut backend = BackendKind::Llvm;
    let mut link_args: Vec<String> = Vec::new();
    let mut big_o_mode: Option<vani::big_o::BigOMode> = None;
    let mut target: Option<String> = None;
    let mut qemu_machine: Option<String> = None;
    let mut idx = from;
    while let Some(arg) = args.get(idx) {
        if let Some(value) = arg.strip_prefix("--backend=") {
            backend = match value {
                "c" => BackendKind::C,
                "llvm" => BackendKind::Llvm,
                other => return Err(format!("unknown backend '{}': expected c|llvm", other)),
            };
            idx += 1;
        } else if arg == "--link-with" {
            let path = args
                .get(idx + 1)
                .ok_or_else(|| "expected a path after '--link-with'".to_string())?;
            link_args.push(path.clone());
            idx += 2;
        } else if let Some(value) = arg.strip_prefix("--link-with=") {
            link_args.push(value.to_string());
            idx += 1;
        } else if arg.starts_with("-l") && arg.len() > 2 {
            link_args.push(arg.clone());
            idx += 1;
        } else if arg == "-o" || arg == "--out" {
            // `-o` is meaningless for run but the legacy parser
            // accepted it; preserve back-compat by consuming the
            // path arg without using it.
            let _ = args
                .get(idx + 1)
                .ok_or_else(|| format!("expected a path after '{}'", arg))?;
            idx += 2;
        } else if arg == "--big-o" {
            big_o_mode = Some(vani::big_o::BigOMode::Auto);
            idx += 1;
        } else if let Some(value) = arg.strip_prefix("--big-o=") {
            match vani::big_o::BigOMode::parse(value) {
                Some(m) => {
                    big_o_mode = Some(m);
                    idx += 1;
                }
                None => {
                    return Err(format!(
                        "unknown --big-o mode '{}'; expected auto|force|off",
                        value,
                    ));
                }
            }
        } else if let Some(triple) = arg.strip_prefix("--target=") {
            target = Some(triple.to_string());
            idx += 1;
        } else if arg == "--target" {
            let triple = args
                .get(idx + 1)
                .ok_or_else(|| "expected a triple after '--target'".to_string())?;
            target = Some(triple.clone());
            idx += 2;
        } else if let Some(board) = arg.strip_prefix("--qemu-machine=") {
            qemu_machine = Some(board.to_string());
            idx += 1;
        } else if arg == "--qemu-machine" {
            let board = args
                .get(idx + 1)
                .ok_or_else(|| "expected a board name after '--qemu-machine'".to_string())?;
            qemu_machine = Some(board.clone());
            idx += 2;
        } else {
            return Err(format!("unexpected argument '{}'", arg));
        }
    }
    Ok((backend, link_args, big_o_mode, target, qemu_machine))
}

fn parse_build_args(
    args: &[String],
    from: usize,
) -> Result<(Option<PathBuf>, Vec<String>, Option<String>, Option<String>, Option<String>), String> {
    let mut out: Option<PathBuf> = None;
    let mut link_args: Vec<String> = Vec::new();
    let mut target: Option<String> = None;
    let mut cpu: Option<String> = None;
    let mut sve: Option<String> = None;  // "sve" or "sve2"
    let mut idx = from;
    while let Some(arg) = args.get(idx) {
        if arg == "-o" || arg == "--out" {
            let path = args
                .get(idx + 1)
                .ok_or_else(|| format!("expected a path after '{}'", arg))?;
            out = Some(PathBuf::from(path));
            idx += 2;
        } else if arg == "--link-with" {
            let path = args
                .get(idx + 1)
                .ok_or_else(|| "expected a path after '--link-with'".to_string())?;
            link_args.push(path.clone());
            idx += 2;
        } else if let Some(value) = arg.strip_prefix("--link-with=") {
            link_args.push(value.to_string());
            idx += 1;
        } else if arg.starts_with("-l") && arg.len() > 2 {
            link_args.push(arg.clone());
            idx += 1;
        } else if let Some(triple) = arg.strip_prefix("--target=") {
            target = Some(triple.to_string());
            idx += 1;
        } else if arg == "--target" {
            let triple = args
                .get(idx + 1)
                .ok_or_else(|| "expected a triple after '--target'".to_string())?;
            target = Some(triple.clone());
            idx += 2;
        } else if let Some(name) = arg.strip_prefix("--cpu=") {
            cpu = Some(name.to_string());
            idx += 1;
        } else if arg == "--cpu" {
            let name = args
                .get(idx + 1)
                .ok_or_else(|| "expected a CPU name after '--cpu'".to_string())?;
            cpu = Some(name.clone());
            idx += 2;
        } else if arg == "--sve2" {
            sve = Some("sve2".to_string());
            idx += 1;
        } else if arg == "--sve" {
            // --sve2 overrides --sve if both are given; handled at use site.
            if sve.is_none() {
                sve = Some("sve".to_string());
            }
            idx += 1;
        } else if arg == "--no-std" {
            // Accepted here; build_program_llvm auto-activates no-std for
            // bare-metal triples, but the explicit flag is also honoured.
            idx += 1;
        } else {
            return Err(format!("unexpected argument '{}'", arg));
        }
    }
    Ok((out, link_args, target, cpu, sve))
}

fn parse_emit_args(
    args: &[String],
    from: usize,
    cmd_name: &str,
) -> Result<
    (BackendKind, Option<PathBuf>, Option<vani::big_o::BigOMode>, Option<String>, Option<u64>),
    String,
> {
    // LLVM is now the default — the project's direction is to move
    // away from the C backend. The `emit-c` legacy alias forces C
    // regardless of this default.
    let mut backend = if cmd_name == "emit-c" {
        BackendKind::C
    } else {
        BackendKind::Llvm
    };
    let mut out: Option<PathBuf> = None;
    let mut big_o_mode: Option<vani::big_o::BigOMode> = None;
    // PERFORMANCE (2026-10-11): lets a build script fold a
    // `stack-depth` gate check into this SAME `emit` invocation
    // instead of running `vanic stack-depth` as a wholly separate
    // process first — see this function's only caller for why that
    // used to pay the full lex+parse+typecheck(+SMT) cost twice for
    // the same file. Mirrors `stack-depth`'s own `--entry=`/`--max=`
    // flags exactly (renamed here to avoid colliding with any future
    // `emit`-specific `--max=`).
    let mut stack_depth_entry: Option<String> = None;
    let mut stack_depth_max: Option<u64> = None;
    let mut idx = from;
    while let Some(arg) = args.get(idx) {
        if let Some(value) = arg.strip_prefix("--stack-depth-entry=") {
            stack_depth_entry = Some(value.to_string());
            idx += 1;
        } else if let Some(value) = arg.strip_prefix("--stack-depth-max=") {
            stack_depth_max = Some(value.parse::<u64>().map_err(|_| {
                format!(
                    "--stack-depth-max=<bytes> expects a non-negative integer, got '{}'",
                    value
                )
            })?);
            idx += 1;
        } else if let Some(value) = arg.strip_prefix("--backend=") {
            if cmd_name == "emit-c" {
                return Err(
                    "'emit-c' forces backend=c; use 'emit --backend=…' to choose"
                        .to_string(),
                );
            }
            backend = match value {
                "c" => BackendKind::C,
                "llvm" => BackendKind::Llvm,
                other => return Err(format!("unknown backend '{}': expected c|llvm", other)),
            };
            idx += 1;
        } else if arg == "-o" || arg == "--out" {
            let path = args
                .get(idx + 1)
                .ok_or_else(|| format!("expected a path after '{}'", arg))?;
            out = Some(PathBuf::from(path));
            idx += 2;
        } else if arg == "--big-o" {
            big_o_mode = Some(vani::big_o::BigOMode::Auto);
            idx += 1;
        } else if let Some(value) = arg.strip_prefix("--big-o=") {
            match vani::big_o::BigOMode::parse(value) {
                Some(m) => {
                    big_o_mode = Some(m);
                    idx += 1;
                }
                None => {
                    return Err(format!(
                        "unknown --big-o mode '{}'; expected auto|force|off",
                        value,
                    ));
                }
            }
        } else {
            return Err(format!("unexpected argument '{}'", arg));
        }
    }
    Ok((backend, out, big_o_mode, stack_depth_entry, stack_depth_max))
}



fn compile_path_or_report(
    _path: &Path,
) -> Result<vani::checker::CheckedProgram, String> {
    match vani::compile_path(_path) {
        Ok((mut c, map)) => {
            // 2026-08-14: print any Severity::Warning diagnostics
            // (e.g. a `to`/`downto` for-loop whose constant bounds
            // contradict the keyword) to stderr -- non-fatal, the
            // build still succeeds. Every CLI command that compiles
            // a file (`build`, `run`, `emit`/`emit-c`, and their
            // cross-compile/QEMU variants) funnels through this one
            // function, so this is the single place that needs to
            // know about warnings at all.
            //
            // `--deny-warnings` (env var VANIC_DENY_WARNINGS, set by
            // the global pre-scan in `run()`) escalates: any warning
            // present turns this into a build failure, same as a
            // real error -- rustc `-D warnings` / gcc `-Werror`
            // equivalent. Flip each warning's own severity to Error
            // before rendering so the printed label reads "error:",
            // not "warning:", matching the CI-fails-so-treat-it-like-
            // one framing.
            if !c.warnings.is_empty() {
                if std::env::var("VANIC_DENY_WARNINGS").is_ok() {
                    for w in &mut c.warnings {
                        w.severity = vani::diagnostic::Severity::Error;
                    }
                    return Err(vani::diagnostic::format_diagnostics_with_files(
                        &map,
                        &c.warnings,
                    ));
                }
                eprint!(
                    "{}",
                    vani::diagnostic::format_diagnostics_with_files(&map, &c.warnings)
                );
            }
            Ok(c)
        }
        Err((map, diagnostics)) => Err(vani::diagnostic::format_diagnostics_with_files(
            &map,
            &diagnostics,
        )),
    }
}

/// BUG-130: `ExitStatus::code()` returns `None` when the child was
/// killed BY A SIGNAL rather than exiting normally (Unix only --
/// Windows processes killed by an unhandled exception still report
/// a code via `.code()`, so `None` doesn't arise there in practice).
/// Every call site here used to fall back to a bare `1` in that
/// case via `.unwrap_or(1)`, which is indistinguishable from a
/// program that legitimately called `exit(1)` -- e.g. a compiled
/// C-backend binary that raises `SIGABRT` (signal 6) was reported by
/// `vanic run` as exit `1`, not the shell-familiar `134` (128 +
/// signal) a directly-executed binary shows, with no indication a
/// signal was involved at all. Report the shell convention instead.
fn child_exit_code(status: &std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    1
}

fn run_program(
    path: &Path,
    link_args: &[String],
    big_o_mode: Option<vani::big_o::BigOMode>,
) -> Result<ExitCode, String> {
    let checked = compile_path_or_report(path)?;
    if let Some(mode) = big_o_mode {
        if mode != vani::big_o::BigOMode::Off {
            for (name, complexity) in vani::big_o::annotate_program(&checked.ir, mode) {
                eprintln!("  fn {}: {}", name, complexity);
            }
        }
    }
    let c = emit_c_via_ssa(&checked.ir);
    let (c_path, bin_path) = temp_paths(path);

    fs::write(&c_path, c)
        .map_err(|error| format!("failed to write '{}': {}", c_path.display(), error))?;

    let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
    // Probe once for `-fopenmp` support and add it when available
    // so `parallel for` loops in the source get actual parallelism.
    // Compilers without OpenMP issue an "unknown pragma" warning
    // and run sequentially — also correct (the verifier proved the
    // body is independent of iteration order).
    let openmp_ok = Command::new(&cc)
        .args(["-fopenmp", "-x", "c", "-E", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let mut cmd = Command::new(&cc);
    cmd.arg(&c_path)
        .arg("-std=c11")
        .arg("-O2")
        // Enable cross-function inlining (the part of -O3 relevant to
        // recursive/trivial-base-case functions like fib). With -O2 alone
        // gcc only inlines functions explicitly marked `inline`; this flag
        // lets it inline small callees based on cost heuristics, closing
        // the ~9% gap vs hand-written C on recursive benchmarks.
        .arg("-finline-functions")
        // Enable the auto-vectoriser (also part of -O3 but absent from -O2).
        // Works with the __restrict__ data pointers in every Vec struct and
        // the _Pragma("GCC ivdep") emitted before every loop: gcc can use
        // SSE2/AVX2/AVX-512 SIMD for Vec-element loops (matmul inner col-loop,
        // sieve mark-composites, stats accumulation) without the aliasing
        // ambiguity that blocks vectorisation in the absence of restrict.
        .arg("-ftree-vectorize")
        // Unlock CPU-native instruction set (AVX-512F/BW/DQ/VL + FMA3 on
        // Ice Lake i5-1035G1). Key wins:
        //   matmul SAXPY:  c += a*b → single vfmadd231epi64 (FMA, 1 insn vs 2)
        //   sieve inner:   8-wide AVX-512 i64 stores vs 4-wide AVX2
        //   general:       better uarch scheduling for the specific CPU model
        // Safe because benchmarks compile and run on the same machine.
        .arg("-march=native")
        // Free the frame-pointer register (rbp) for use as a general-purpose
        // register in tight loops. Saves 1 instruction per function entry/exit
        // and reduces register spills in register-pressure inner loops.
        .arg("-fomit-frame-pointer");
    // Layer 4.1 of `unsafe.md` — stack canaries. Opt-in via the
    // same embedded gate as Layer 1.1 / 1.2. `-fstack-protector-
    // strong` catches stack-smashing in any function with
    // buffers, allocas, or string operations at ~2 instructions
    // per frame. Free defense-in-depth when the build target is
    // embedded; held back from default hosted builds so we
    // don't perturb the existing parity / perf baseline.
    apply_embedded_cc_hardening(&mut cmd);
    // Link pthread on POSIX so the `task` lowering's
    // pthread_create / pthread_join references resolve.
    // glibc folds -lpthread into libc on modern systems;
    // -pthread is the portable spelling and is also a
    // no-op when libgomp already brings pthread in via
    // -fopenmp. On Windows the runtime uses CreateThread
    // (kernel32.lib is linked by default) and
    // WaitOnAddress / WakeByAddressSingle (kernel32 +
    // synchronization.lib).
    if !cfg!(target_os = "windows") {
        cmd.arg("-pthread");
        // Link libm so libm symbols emitted by the math
        // builtins (sqrt / sin / cos / pow / floor / ceil
        // / fabs) resolve at link time. glibc keeps the
        // math functions in libm; modern Apple SDKs / BSDs
        // ship the same set in libm. Windows has the math
        // functions in the C runtime (msvcrt) — no extra
        // flag needed. Closure #299.
        cmd.arg("-lm");
    } else {
        cmd.arg("-lsynchronization");
        // Winsock2 for socket / bind / listen / accept / recv / send
        // / closesocket. On Windows the pragma comment(lib,...) in
        // the emitted C is MSVC-only; MinGW/gcc needs an explicit flag.
        cmd.arg("-lws2_32");
    }
    if openmp_ok {
        cmd.arg("-fopenmp");
    }
    // Closure #274: user-supplied link inputs (`--link-with PATH`
    // / `-l<name>`) trail the vāṇी source so symbol resolution
    // sees vāṇी's `call abs(...)` first and then the providing
    // object / library.
    for extra in link_args {
        cmd.arg(extra);
    }
    let compile_out = cmd
        .arg("-o")
        .arg(&bin_path)
        .output()
        .map_err(|error| format!("failed to invoke {}: {}", cc, error))?;

    if !compile_out.status.success() {
        return Err(format!(
            "{} failed while compiling '{}' (left at this path for debugging):\n{}",
            cc,
            c_path.display(),
            String::from_utf8_lossy(&compile_out.stderr).trim_end()
        ));
    }

    let run_result = Command::new(&bin_path).status();
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&bin_path);
    let status = run_result
        .map_err(|error| format!("failed to run '{}': {}", bin_path.display(), error))?;

    Ok(ExitCode::from(child_exit_code(&status) as u8))
}

/// LLVM equivalent of `run_program`. Emits `.ll`, runs it through
/// `lli`, returns the program's exit code. `LLI` env var overrides
/// the default `lli` binary lookup, mirroring `CC` for the C path.
fn run_program_llvm(
    path: &Path,
    big_o_mode: Option<vani::big_o::BigOMode>,
) -> Result<ExitCode, String> {
    let checked = compile_path_or_report(path)?;
    if let Some(mode) = big_o_mode {
        if mode != vani::big_o::BigOMode::Off {
            for (name, complexity) in vani::big_o::annotate_program(&checked.ir, mode) {
                eprintln!("  fn {}: {}", name, complexity);
            }
        }
    }
    let ll = emit_llvm_via_ssa(&checked.ir);
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("program");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ll_path = env::temp_dir().join(format!("vanic-{}-{}-{}.ll", stem, pid, nanos));
    fs::write(&ll_path, ll)
        .map_err(|error| format!("failed to write '{}': {}", ll_path.display(), error))?;

    let lli = env::var("LLI").unwrap_or_else(|_| "lli".to_string());
    let mut cmd = Command::new(&lli);
    // The LLVM backend emits `parallel for` lowerings that call
    // GOMP_parallel / omp_get_thread_num / omp_get_num_threads
    // from libgomp.so. Probe the well-known soname; if present,
    // tell lli to load it so JIT calls resolve. When absent, the
    // OpenMP entries are unresolved but only get called by
    // `parallel for` sites — pure-sequential programs still run.
    add_libgomp_load_flags(&mut cmd);
    // MATH-1: sort()'s `intent_vec_{i64,double}__sort` lives in
    // sort_runtime.c and is only linked in by AOT builds; the JIT needs
    // it loaded as a shared library too.
    if let Some(sort_lib) = sort_runtime_shared_lib() {
        cmd.arg(format!("-load={}", sort_lib.display()));
    }
    // BUG-40: see parallel_runtime_shared_lib's doc comment.
    if let Some(par_lib) = parallel_runtime_shared_lib() {
        cmd.arg(format!("-load={}", par_lib.display()));
    }
    // BUG-5 / L25: Windows-only; see mingw_ansi_stdio_shared_lib's doc comment.
    if let Some(ansi_lib) = mingw_ansi_stdio_shared_lib() {
        cmd.arg(format!("-load={}", ansi_lib.display()));
    }
    // lli's MCJIT isn't thread-safe for concurrent function
    // resolution; cap libgomp to a single thread when JITting so
    // `parallel for` runs serially under the JIT. AOT builds
    // (`vanic build`) leave the env alone and get real
    // parallelism. Users who want JIT'd parallelism can override.
    if env::var("OMP_NUM_THREADS").is_err() {
        cmd.env("OMP_NUM_THREADS", "1");
    }
    cmd.arg(&ll_path);
    let run_result = cmd.status();
    let _ = fs::remove_file(&ll_path);
    let status = run_result
        .map_err(|error| format!("failed to invoke {}: {}", lli, error))?;
    Ok(ExitCode::from(child_exit_code(&status) as u8))
}

/// Probe known libgomp.so paths and add `-load=<path>` flags to
/// `cmd` for each one that exists. lli silently ignores duplicates
/// and unknown paths. Order matters only when symbols collide,
/// which they don't between libgomp versions.
fn add_libgomp_load_flags(cmd: &mut Command) {
    const CANDIDATES: &[&str] = &[
        "/usr/lib/x86_64-linux-gnu/libgomp.so.1",
        "/lib/x86_64-linux-gnu/libgomp.so.1",
        "/usr/lib64/libgomp.so.1",
        "/usr/lib/aarch64-linux-gnu/libgomp.so.1",
        // Mac (Homebrew clang's libomp.dylib also works because
        // lli on macOS can resolve both libgomp and libomp).
        "/opt/homebrew/opt/libomp/lib/libomp.dylib",
        "/usr/local/opt/libomp/lib/libomp.dylib",
    ];
    for path in CANDIDATES {
        if std::path::Path::new(path).exists() {
            cmd.arg(format!("-load={}", path));
            return;
        }
    }
    // `INTENT_LIBGOMP` env override for non-standard paths.
    if let Ok(p) = env::var("INTENT_LIBGOMP") {
        if std::path::Path::new(&p).exists() {
            cmd.arg(format!("-load={}", p));
        }
    }
}

/// MATH-1: compile `sort_runtime.c` into a host shared library so
/// `lli -load=<path>` can resolve `intent_vec_{i64,double}__sort` under
/// the JIT. `build_program_llvm` (AOT) links the same source as a static
/// object via `cc`; a JIT session needs a dynamically loadable image
/// instead, which that path never produced — `vanic run`/`vanic test`
/// left `sort()` on `Vec<i64>`/`Vec<f64>` permanently unresolved
/// ("Symbols not found: intent_vec_{i64,double}__sort"), independent of
/// element type. Compiled once per process and cached (every `vanic
/// test` invocation runs this for every file in the loop; recompiling a
/// tiny always-identical C file per file would be pure waste). Returns
/// `None` on any compile failure, same as a missing libgomp — `sort()`
/// calls then surface the JIT's own "Symbols not found" error.
fn sort_runtime_shared_lib() -> Option<&'static Path> {
    static LIB: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    LIB.get_or_init(|| {
        let ext = if cfg!(target_os = "windows") {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let sort_c_path = env::temp_dir().join(format!("vanic-sortlib-{}-{}.c", pid, nanos));
        let sort_lib_path =
            env::temp_dir().join(format!("vanic-sortlib-{}-{}.{}", pid, nanos, ext));
        fs::write(&sort_c_path, include_str!("sort_runtime.c")).ok()?;
        let cc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
        let out = Command::new(&cc)
            .args(["-O3", "-shared", "-fPIC", "-march=native"])
            .arg(&sort_c_path)
            .arg("-o")
            .arg(&sort_lib_path)
            .output();
        let _ = fs::remove_file(&sort_c_path);
        match out {
            Ok(o) if o.status.success() && sort_lib_path.exists() => Some(sort_lib_path),
            _ => None,
        }
    })
    .as_deref()
}

/// BUG-40 (2026-07-29): `parallel for` calls `intent_pool_run`
/// (defined in `parallel_runtime.c`, the pthreads thread-pool
/// runtime) — `build_program_llvm` (AOT) compiles it as a static
/// object and links it into the final binary, but `vanic run`'s
/// JIT (`lli`) never got the equivalent `-load`able shared library
/// the way `sort_runtime_shared_lib` already does for `sort()`.
/// Every `parallel for` program failed under `vanic run`/`vanic
/// test` with "Symbols not found: [ intent_pool_run ]", while
/// `vanic build` + running the binary worked fine — found auditing
/// `intermediate/06c_fnptr_primer.md`'s own "this compiles" example.
/// Same pattern as `sort_runtime_shared_lib`, plus `-lpthread`/
/// `-pthread` so the pthread symbols `intent_pool_run` itself calls
/// resolve inside the standalone shared library (a static object
/// relies on the final binary's own pthread linkage; a `-load`ed
/// `.so`/`.dll` has none of that unless it's self-contained).
fn parallel_runtime_shared_lib() -> Option<&'static Path> {
    static LIB: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    LIB.get_or_init(|| {
        let ext = if cfg!(target_os = "windows") {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let par_c_path = env::temp_dir().join(format!("vanic-parlib-{}-{}.c", pid, nanos));
        let par_lib_path =
            env::temp_dir().join(format!("vanic-parlib-{}-{}.{}", pid, nanos, ext));
        fs::write(&par_c_path, include_str!("parallel_runtime.c")).ok()?;
        let cc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
        let mut cmd = Command::new(&cc);
        cmd.args(["-O2", "-shared", "-fPIC", "-march=native"]);
        cmd.arg(&par_c_path).arg("-o").arg(&par_lib_path);
        if cfg!(target_os = "windows") {
            cmd.arg("-lpthread");
        } else {
            cmd.arg("-pthread");
        }
        let out = cmd.output();
        let _ = fs::remove_file(&par_c_path);
        match out {
            Ok(o) if o.status.success() && par_lib_path.exists() => Some(par_lib_path),
            _ => None,
        }
    })
    .as_deref()
}

/// BUG-5 / L25: on Windows, `lli`'s JIT symbol resolver only sees
/// symbols exported from a *loaded DLL* — it can't reach into the
/// static archive (`libmingwex.a`) where MinGW's ANSI/C99-compliant
/// `__mingw_vsnprintf`/`__mingw_vprintf` (2-digit scientific-notation
/// exponents, matching the C backend) actually live. `vanic build`
/// (AOT) resolves them fine via ordinary static linking; the JIT
/// needs the same two functions packaged as a `-load`able shared
/// library instead. `mingw_ansi_stdio_shim.c`/`.def` force-link and
/// re-export them under their real names, so `backend_llvm.rs`'s
/// `declare`d externs resolve unchanged on both paths. Compiled once
/// per process and cached, same pattern as `sort_runtime_shared_lib`.
/// Returns `None` on any compile failure; non-Windows hosts never
/// need this (their `printf`/`snprintf` externs resolve directly).
#[cfg(target_os = "windows")]
fn mingw_ansi_stdio_shared_lib() -> Option<&'static Path> {
    static LIB: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    LIB.get_or_init(|| {
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let c_path = env::temp_dir().join(format!("vanic-ansilib-{}-{}.c", pid, nanos));
        let def_path = env::temp_dir().join(format!("vanic-ansilib-{}-{}.def", pid, nanos));
        let dll_path = env::temp_dir().join(format!("vanic-ansilib-{}-{}.dll", pid, nanos));
        fs::write(&c_path, include_str!("mingw_ansi_stdio_shim.c")).ok()?;
        fs::write(&def_path, include_str!("mingw_ansi_stdio_shim.def")).ok()?;
        let cc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
        let out = Command::new(&cc)
            .args(["-O2", "-shared", "-fPIC"])
            .arg(&c_path)
            .arg(&def_path)
            .arg("-o")
            .arg(&dll_path)
            .output();
        let _ = fs::remove_file(&c_path);
        let _ = fs::remove_file(&def_path);
        match out {
            Ok(o) if o.status.success() && dll_path.exists() => Some(dll_path),
            _ => None,
        }
    })
    .as_deref()
}

#[cfg(not(target_os = "windows"))]
fn mingw_ansi_stdio_shared_lib() -> Option<&'static Path> {
    None
}

/// Drop lli's signal-handler diagnostics from a captured stderr.
/// When an Intent program aborts (failed assert, divisor=0, etc.),
/// lli intercepts SIGABRT and dumps "PLEASE submit a bug report",
/// "Stack dump:", and a long native backtrace. None of that is
/// useful to an Intent user — the line that *is* useful (e.g.
/// `assertion failed: ...`) was printed earlier by the program
/// itself. Truncate at the first lli-internal marker.
/// Resolve a list of CLI args into a flat list of `.vani` files,
/// shared by `vanic test` and `vanic fmt`. Each arg is treated
/// as a file or a directory; a directory expands recursively to
/// every `*.vani` descendant, alphabetized. Dot-prefixed
/// directories (`.git`, `.cargo`, etc.) are skipped.
fn expand_intent_paths(args: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    for raw in args {
        let path = PathBuf::from(raw);
        if path.is_dir() {
            walk_intent_files(&path, &mut files).map_err(|e| {
                format!("failed to read directory '{}': {}", path.display(), e)
            })?;
        } else {
            files.push(path);
        }
    }
    Ok(files)
}

/// Append every `*.vani` file under `dir` to `out`, recursing
/// into subdirectories in alphabetical order. Skips entries whose
/// name starts with `.` so `vanic fmt --check .` doesn't drill
/// into `.git/`, `.cargo/`, etc.
fn walk_intent_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            walk_intent_files(&path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("vani") {
            out.push(path);
        }
    }
    Ok(())
}

/// Minimal JSON-string escaping for paths and short reason strings
/// embedded in `vanic test --json` output. Just the basics: `\"`,
/// `\\`, control chars escaped as `\uXXXX`. We don't pull in a
/// JSON-emitter crate for this — the entire `--json` payload is
/// hand-shaped, mirroring `format_diagnostics_json_with_files`.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn trim_lli_backtrace(stderr: &str) -> String {
    const MARKERS: &[&str] = &["PLEASE submit a bug report", "Stack dump:"];
    let mut cut = stderr.len();
    for m in MARKERS {
        if let Some(idx) = stderr.find(m) {
            if idx < cut {
                cut = idx;
            }
        }
    }
    let trimmed = stderr[..cut].trim_end();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{}\n", trimmed)
    }
}

/// Like `run_program_llvm` but captures stdout+stderr instead of
/// inheriting the parent's. Returns `(exit_code, stdout, stderr)` so
/// callers (notably `vanic test`) can decide whether to show output.
fn run_program_llvm_capture(path: &Path) -> Result<(i32, String, String), String> {
    let checked = compile_path_or_report(path)?;
    let ll = emit_llvm_via_ssa(&checked.ir);
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("program");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ll_path = env::temp_dir().join(format!("vanic-{}-{}-{}.ll", stem, pid, nanos));
    fs::write(&ll_path, ll)
        .map_err(|error| format!("failed to write '{}': {}", ll_path.display(), error))?;

    let lli = env::var("LLI").unwrap_or_else(|_| "lli".to_string());
    let mut cmd = Command::new(&lli);
    add_libgomp_load_flags(&mut cmd);
    // MATH-1: see run_program_llvm's identical comment.
    if let Some(sort_lib) = sort_runtime_shared_lib() {
        cmd.arg(format!("-load={}", sort_lib.display()));
    }
    // BUG-40: see run_program_llvm's identical comment.
    if let Some(par_lib) = parallel_runtime_shared_lib() {
        cmd.arg(format!("-load={}", par_lib.display()));
    }
    // BUG-5 / L25: see run_program_llvm's identical comment.
    if let Some(ansi_lib) = mingw_ansi_stdio_shared_lib() {
        cmd.arg(format!("-load={}", ansi_lib.display()));
    }
    if env::var("OMP_NUM_THREADS").is_err() {
        cmd.env("OMP_NUM_THREADS", "1");
    }
    cmd.arg(&ll_path);
    let output_result = cmd.output();
    let _ = fs::remove_file(&ll_path);
    let out = output_result
        .map_err(|error| format!("failed to invoke {}: {}", lli, error))?;
    Ok((
        child_exit_code(&out.status),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// XL2 follow-up (2026-07-28): `is_test` has parsed onto every
/// `Function` since 2026-07-16 (see `ast::Function::is_test`'s doc
/// comment), but `vanic test` never consumed the flag — a
/// `#[test]`-only file (no `fn main`) simply failed to compile with
/// "program must define fn main() -> i64", contradicting the CLI
/// reference's documented harness-mode example. This closes the
/// gap: a file with no top-level `fn main` and at least one
/// `#[test]` fn runs in harness mode (each test gets its own
/// synthesized driver, see `run_test_function`); a file that already
/// defines `main` keeps running in legacy mode unchanged.
/// One discovered `#[test]` fn: its name plus whether it's also
/// `#[should_panic]` (Test-fw Phase C) -- inverts pass/fail for that
/// one test in the caller's loop.
#[derive(Clone)]
struct HarnessTestFn {
    name: String,
    should_panic: bool,
}

/// Detects every `#[test]` fn in a file, and also reports whether it
/// declares a top-level `fn main() -> i64` (no params, matching the
/// exact check `run_test_function` already uses to strip an existing
/// `main` before synthesizing its own). BUG-226: a file with NEITHER
/// `#[test]` fns NOR `fn main` -- an ordinary library/module file, the
/// overwhelmingly common shape of a Kosh package's `src/lib.vani` (or
/// any `use "other.vani";`-included module file with no entry point
/// of its own) -- used to fall through to "Legacy" mode purely by
/// elimination once `harness_fns` came back empty, which requires
/// `fn main` and therefore ALWAYS fails for such a file with "program
/// must define fn main() -> i64". Confirmed live: bare `vanic test`
/// from any Kosh package root (the Test-fw Phase E default, which
/// recurses the whole package tree) reports its own `src/lib.vani` as
/// a spurious "FAILED (compile)" result -- not a real problem with
/// the package, a false positive in test discovery itself. The
/// original Phase E comment reasoned `detect_harness_test_fns` "only
/// ever picks up genuine `#[test]`-containing, main-less files, so
/// this is safe even if a dependency happens to ship one" -- true for
/// what it detects, but didn't account for the fall-through case: a
/// file that's neither. The call site now treats "no `#[test]` fns
/// AND no `fn main`" as its own case (skip, not a test file at all),
/// distinct from "no `#[test]` fns but has `fn main`" (still runs
/// Legacy mode exactly as before -- that shape is a genuine
/// standalone runnable program, and "does it exit 0" is still the
/// right smoke test for it).
fn detect_harness_test_fns_and_main(path: &Path) -> (Vec<HarnessTestFn>, bool) {
    let Ok(source) = fs::read_to_string(path) else {
        return (Vec::new(), false);
    };
    let Ok(tokens) = vani::lexer::lex(&source) else {
        return (Vec::new(), false);
    };
    let (program, _parse_errors) = vani::parser::parse(tokens);
    // Test-fw Phase A (2026-08-14): a file may define `#[test]` fns
    // alongside a real `fn main` -- mirrors Rust's own `#[cfg(test)]
    // mod tests` coexisting with a binary crate's `fn main`. Used to
    // silently skip harness mode entirely whenever `fn main` was
    // present, so the `#[test]` fns were never discovered or run --
    // no error, just silence. `run_test_function` now strips the
    // original `main` before synthesizing its own, so this can
    // report every `#[test]` fn regardless of whether `fn main` is
    // also there.
    let test_fns = program
        .functions
        .iter()
        .filter(|f| f.is_test)
        .map(|f| HarnessTestFn {
            name: f.name.clone(),
            should_panic: f.is_should_panic,
        })
        .collect();
    let has_main = program
        .functions
        .iter()
        .any(|f| f.name == "main" && f.params.is_empty());
    (test_fns, has_main)
}

/// Compile+run a single `#[test]` fn from `path` in isolation: write
/// a sibling temp file (same directory, so relative `use` imports
/// still resolve) containing the original source plus a synthesized
/// `fn main() -> i64 { return <fn_name>(); }`, then reuse the normal
/// LLVM run-and-capture path. Running each test as its own process
/// means one test's `assert` abort doesn't take out the rest of the
/// suite. Mirrors `run_program_llvm_capture`'s Result shape so
/// callers share pass/fail/compile-error handling with legacy mode.
fn run_test_function(path: &Path, fn_name: &str) -> Result<(i32, String, String), String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("failed to read '{}': {}", path.display(), error))?;
    // Test-fw Phase A (2026-08-14): the source may already define a
    // real `fn main` alongside its `#[test]` fns -- appending a
    // second `fn main` verbatim would be a duplicate-definition
    // compile error. Re-parse and drop the original `main` (if any)
    // via the existing formatter round-trip (src/format.rs) rather
    // than fragile string surgery (a textual search for "fn main"
    // could match inside a comment or string literal), then append
    // the synthesized one. If lexing/parsing fails here, fall back to
    // the raw source unchanged -- the eventual compile step already
    // surfaces real parse errors cleanly as a "FAILED (compile)"
    // result, same as before this change.
    let synth_source = match vani::lexer::lex(&source) {
        Ok(tokens) => {
            let (mut program, _parse_errors) = vani::parser::parse(tokens);
            program
                .functions
                .retain(|f| !(f.name == "main" && f.params.is_empty()));
            let stripped = vani::format::format_program(&program);
            format!(
                "{}\n\nfn main() -> i64 {{\n  return {}();\n}}\n",
                stripped, fn_name
            )
        }
        Err(_) => format!(
            "{}\n\nfn main() -> i64 {{\n  return {}();\n}}\n",
            source, fn_name
        ),
    };
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|name| name.to_str()).unwrap_or("test");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let synth_path = dir.join(format!(".vanic-test-{}-{}-{}-{}.vani", stem, fn_name, pid, nanos));
    fs::write(&synth_path, synth_source)
        .map_err(|error| format!("failed to write '{}': {}", synth_path.display(), error))?;
    let result = run_program_llvm_capture(&synth_path);
    let _ = fs::remove_file(&synth_path);
    result
}

/// AOT-compile to a native binary via the LLVM backend.
/// Pipeline: emit `.ll` → `llc -filetype=obj` → `.o` → `cc -o` → binary.
/// `out_path` overrides the default (source-stem in the cwd).
/// `target` is an optional LLVM target triple (e.g. `arm-none-eabi`).
/// When set, `--mtriple=<triple>` is passed to `llc` and the appropriate
/// cross-linker (`$CROSS_CC` or `<triple>-gcc`) replaces the host `cc`.
fn build_program_llvm(
    path: &Path,
    out_path: Option<&Path>,
    link_args: &[String],
    target: Option<&str>,
    cpu: Option<&str>,
    sve: Option<&str>,
) -> Result<ExitCode, String> {
    let checked = compile_path_or_report(path)?;
    vani::backend_llvm::set_target_triple(target.unwrap_or(""));
    let ll = with_target_triple(emit_llvm_via_ssa(&checked.ir), target);
    let ll = match target {
        Some(t) if is_hosted_32bit_triple(t) => size_t_abi_32(ll),
        _ => ll,
    };
    let ll_uses_gomp = ll.contains("call void @GOMP_parallel(");
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("program");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ll_path       = env::temp_dir().join(format!("vanic-{}-{}-{}.ll",     stem, pid, nanos));
    let opt_path      = env::temp_dir().join(format!("vanic-{}-{}-{}.opt.ll", stem, pid, nanos));
    let obj_path      = env::temp_dir().join(format!("vanic-{}-{}-{}.o",      stem, pid, nanos));
    let sort_c_path   = env::temp_dir().join(format!("vanic-{}-{}-{}-sort.c", stem, pid, nanos));
    let sort_obj_path = env::temp_dir().join(format!("vanic-{}-{}-{}-sort.o", stem, pid, nanos));
    let par_c_path    = env::temp_dir().join(format!("vanic-{}-{}-{}-par.c",  stem, pid, nanos));
    let par_obj_path  = env::temp_dir().join(format!("vanic-{}-{}-{}-par.o",  stem, pid, nanos));
    fs::write(&ll_path, ll)
        .map_err(|error| format!("failed to write '{}': {}", ll_path.display(), error))?;
    if let Ok(keep) = env::var("VANIC_KEEP_IR") {
        let _ = fs::copy(&ll_path, &keep);
    }

    // Compile the sort runtime C helper (introsort for Vec<i64> / Vec<f64>).
    // The LLVM IR emits `declare` for @intent_vec_{i64,double}__sort; the
    // definitions live in src/sort_runtime.c and are included here as a
    // compile-time string so the binary remains self-contained.
    // Skip for bare-metal targets (no libc / stdint.h) — those binaries will
    // get a linker error if sort() is called, which is the correct signal.
    let helper_cache_dir = runtime_obj_cache_dir();
    let sort_compiled = if !is_bare_metal_triple(target.unwrap_or("")) {
        // Use the cross compiler for cross targets; host CC otherwise.
        let cc_for_sort = if let Some(triple) = target {
            cross_cc_for_triple(triple)
        } else {
            env::var("CC").unwrap_or_else(|_| "gcc".to_string())
        };
        // -march=native only makes sense for host builds -- and
        // since it's part of `extra_args` below, host vs. cross
        // builds naturally get distinct cache entries with no
        // special-casing needed in compile_runtime_helper_cached.
        let mut sort_args: Vec<&str> = vec!["-O3", "-c"];
        if target.is_none() {
            sort_args.push("-march=native");
        }
        compile_runtime_helper_cached(
            "sort_runtime",
            "sort",
            "sort",
            include_str!("sort_runtime.c"),
            &cc_for_sort,
            &sort_args,
            &sort_c_path,
            &sort_obj_path,
            helper_cache_dir.as_deref(),
        )
    } else {
        false
    };

    // Compile the parallel-for runtime (pthreads thread pool).
    // The LLVM IR emits `declare void @intent_pool_run(...)`;
    // the definition lives in src/parallel_runtime.c.
    // Skip for bare-metal (no pthreads) and cross (non-trivial path).
    let par_compiled = if !is_bare_metal_triple(target.unwrap_or("")) && target.is_none() {
        let cc_for_par = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
        compile_runtime_helper_cached(
            "parallel_runtime",
            "parallel",
            "parallel-for",
            include_str!("parallel_runtime.c"),
            &cc_for_par,
            &["-O2", "-c", "-march=native"],
            &par_c_path,
            &par_obj_path,
            helper_cache_dir.as_deref(),
        )
    } else {
        false
    };

    // Optional opt(1) pass: promotes our alloca-heavy locals into
    // SSA values (mem2reg), inlines small functions, and folds
    // constants before llc sees the IR. Skipped silently if `opt`
    // is not installed — the build still completes with llc's own
    // optimizer (the -O=2 below).
    let opt = env::var("OPT").unwrap_or_else(|_| "opt".to_string());
    // CPU selection for opt and llc:
    //   --cpu=<name>  explicit override (e.g. cortex-a72, neoverse-n2)
    //   host build    default to "native" so AVX2/AVX-512 is available
    //   cross build   no -mcpu unless --cpu= is given; llc uses the
    //                 target triple's default CPU
    let opt_mcpu: Option<&str> = cpu.or(if target.is_none() { Some("native") } else { None });
    let llc_input = match {
        let mut cmd = Command::new(&opt);
        cmd.args(opt_target_args(target, opt_mcpu));
        cmd.arg("-S")
            .arg(&ll_path)
            .arg("-o")
            .arg(&opt_path)
            .output()
    }
    {
        Ok(o) if o.status.success() => {
            if let Ok(keep) = env::var("VANIC_KEEP_OPT_IR") {
                let _ = fs::copy(&opt_path, &keep);
            }
            opt_path.clone()
        }
        // `opt` exists but choked: emit the stderr and keep going
        // with the unoptimized IR so the user still gets a binary.
        Ok(o) => {
            eprintln!(
                "warning: {} failed (continuing with unoptimized IR):\n{}",
                opt,
                String::from_utf8_lossy(&o.stderr).trim_end()
            );
            ll_path.clone()
        }
        // Tool missing entirely (cargo + no LLVM dev tools) — same
        // fallback. Don't make `vanic build` require `opt`.
        Err(_) => ll_path.clone(),
    };

    let llc = env::var("LLC").unwrap_or_else(|_| "llc".to_string());
    let mut llc_cmd = Command::new(&llc);
    llc_cmd.arg("-filetype=obj");
    // For cross-compilation, pass the target triple so llc selects
    // the right instruction-set backend. Without this the host triple
    // is used (x86-64 on most dev machines).
    if let Some(triple) = target {
        let triple = &llvm_cross_triple(triple);
        llc_cmd.arg(format!("--mtriple={}", triple));
        // 2026-12-25: the platform's standard ABI, so objects link against
        // the distro's libc/libm (riscv64 needed lp64d; armhf hard-float).
        llc_cmd.args(linux_abi_llc_args(triple));
        // Bare-metal / noOS targets need position-independent code
        // disabled (PIE relocations don't exist on ELF-for-ROM).
        // For Linux cross-targets keep PIC — the dynamic linker needs it.
        if !is_bare_metal_triple(triple) {
            llc_cmd.arg("-relocation-model=pic");
        }
    } else {
        // Host build: use the native CPU to lower vector IR to the widest
        // available ISA (AVX2, AVX-512). Matches the -mcpu=native passed
        // to opt above so the IR and the lowering agree on feature set.
        llc_cmd.arg("-relocation-model=pic");
    }
    // Apply CPU tuning: --cpu=<name> wins; host builds default to native.
    let llc_mcpu: &str = cpu.unwrap_or(if target.is_none() { "native" } else { "" });
    if !llc_mcpu.is_empty() {
        llc_cmd.arg(format!("-mcpu={}", llc_mcpu));
    }
    // SVE / SVE2 opt-in: --sve / --sve2 forward +sve / +sve2 to llc as -mattr.
    // Only valid for AArch64 targets; error early on other targets to avoid a
    // confusing llc diagnostic.
    if let Some(sve_level) = sve {
        let is_aarch64 = target
            .map(|t| t.starts_with("aarch64") || t.starts_with("arm64"))
            .unwrap_or_else(|| cfg!(target_arch = "aarch64"));
        if !is_aarch64 {
            return Err(format!(
                "--{} requires an AArch64 target (e.g. --target=aarch64-unknown-linux-gnu); \
                 current target: {}",
                sve_level,
                target.unwrap_or("<host>")
            ));
        }
        llc_cmd.arg(format!("-mattr=+{}", sve_level));
    }
    // Default to -O=3. The verifier proves safety upstream so
    // the optimizer is free to assume no UB on the proved paths.
    // Users can override the optimization level by setting LLC
    // to a wrapper script if they need a different level.
    llc_cmd.arg("-O=3");
    llc_cmd.arg("-o").arg(&obj_path).arg(&llc_input);
    let llc_out = llc_cmd
        .output()
        .map_err(|error| format!("failed to invoke {}: {}", llc, error))?;
    if !llc_out.status.success() {
        let _ = fs::remove_file(&opt_path);
        let _ = fs::remove_file(&ll_path);
        return Err(format!(
            "{} failed while lowering '{}' (left at this path for debugging):\n{}",
            llc,
            llc_input.display(),
            String::from_utf8_lossy(&llc_out.stderr).trim_end()
        ));
    }

    let bin_path: PathBuf = match out_path {
        Some(p) => p.to_path_buf(),
        None => PathBuf::from(stem),
    };
    // Select the linker. For cross-compilation:
    //   1. $CROSS_CC env var (explicit override)
    //   2. <triple>-gcc, stripping "unknown-" from the triple
    //      (arm-none-eabi-gcc, riscv32-elf-gcc, aarch64-linux-gnu-gcc …)
    //   3. $CC / cc for host builds
    let (cc, is_cross) = if let Some(triple) = target {
        (cross_cc_for_triple(triple), true)
    } else {
        (env::var("CC").unwrap_or_else(|_| "cc".to_string()), false)
    };
    let bare_metal = target.map(is_bare_metal_triple).unwrap_or(false);
    let mut link_cmd = Command::new(&cc);
    link_cmd.arg(&obj_path);
    if bare_metal {
        // Bare-metal: no libc, no libm, no OpenMP, no host thread libs.
        // The user supplies their own linker script via link_args if needed.
    } else if is_cross {
        // Linux cross-targets: keep libm; skip -fopenmp (cross libgomp
        // path is non-trivial — leave it to the user via link_args).
        link_cmd.arg("-lm");
    } else if cfg!(target_os = "windows") {
        // Host Windows build
        link_cmd.arg("-lsynchronization");
        link_cmd.arg("-lws2_32");
    } else {
        // Host POSIX build — intent_pool_run uses pthreads. Programs that
        // fall back to the tree backend (e.g. `parallel for` reductions)
        // lower to libgomp instead, so link it when the IR calls it.
        link_cmd.arg("-lpthread");
        if ll_uses_gomp {
            link_cmd.arg("-fopenmp");
        }
        // BUG-112: this branch omitted `-lm`, unlike the identical
        // host-C-backend link command a few hundred lines up (see
        // its own "Closure #299" comment) and unlike the `is_cross`
        // branch just above, which both correctly link libm. Every
        // vāṇी program's runtime unconditionally emits math-builtin
        // helper functions (`intent_f64_normal_pdf` / `_cdf`,
        // `intent_f64_wrap`, etc.) referencing libm symbols
        // (`exp`/`erf`/`fmod`/...) whether or not the program
        // actually calls them, so `vanic build` (LLVM AOT, this
        // path) failed to link ANY program on a host whose default
        // `cc` invocation doesn't already implicitly pull in libm
        // (`ld: undefined reference to 'exp'` etc.) unless the user
        // manually passed `-lm` via `-l<name>`. `vanic run` (LLVM
        // via `lli`) was unaffected (`lli` auto-resolves libc/libm
        // symbols — see this file's own "LLVM-JIT via lli
        // auto-resolves" comment) which is why this stayed hidden
        // despite `vanic run` being the far more common path.
        link_cmd.arg("-lm");
    }
    // Layer 4.1 of `unsafe.md` — same toolchain hardening on
    // the LLVM-backend link path. See `apply_embedded_cc_hardening`.
    if !bare_metal {
        apply_embedded_cc_hardening(&mut link_cmd);
    }
    // Sort runtime object (compiled above from src/sort_runtime.c).
    if sort_compiled {
        link_cmd.arg(&sort_obj_path);
    }
    // Parallel-for runtime object (compiled above from src/parallel_runtime.c).
    if par_compiled {
        link_cmd.arg(&par_obj_path);
    }
    // FFI follow-up: user-supplied link inputs follow the vāṇī
    // object so symbol resolution sees vāṇī's `extern "C" fn` call
    // sites first and then the providing object/library.
    for extra in link_args {
        link_cmd.arg(extra);
    }
    let link_out = link_cmd
        .arg("-o")
        .arg(&bin_path)
        .output()
        .map_err(|error| format!("failed to invoke {}: {}", cc, error))?;
    let _ = fs::remove_file(&ll_path);
    let _ = fs::remove_file(&opt_path);
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&sort_obj_path);
    let _ = fs::remove_file(&par_obj_path);
    if !link_out.status.success() {
        let stderr = String::from_utf8_lossy(&link_out.stderr);
        // `parallel for ... reduce` needs the OpenMP runtime; say which
        // package provides it instead of leaving a bare linker error.
        let hint = if ll_uses_gomp
            && (stderr.contains("GOMP_") || stderr.contains("omp_get_") || stderr.contains("-lgomp") || stderr.contains("fopenmp"))
        {
            "\n\nhelp: this program uses `parallel for ... reduce`, which links the OpenMP runtime. \
             Install it (Debian/Ubuntu: `sudo apt install libgomp1`; Fedora: `sudo dnf install libgomp`; \
             Alpine: `apk add libgomp`; macOS: `brew install libomp`) -- see INSTALL.md."
        } else {
            ""
        };
        return Err(format!(
            "{} failed while linking:\n{}{}",
            cc,
            stderr.trim_end(),
            hint
        ));
    }
    Ok(ExitCode::SUCCESS)
}

/// Layer 4.1 of `unsafe.md` — add toolchain-level hardening
/// flags to a `cc` / `clang` invocation when the embedded gate
/// is on (`INTENT_TARGET_EMBEDDED=1`). The flags applied today:
///
/// - `-fstack-protector-strong` — emits a stack canary on every
///   function that has a buffer, alloca, or string operation,
///   catching the classic "smash the canary, overwrite the
///   return address" exploit class. Cost: ~2 instructions per
///   protected frame. The `-strong` variant balances coverage
///   vs perf (vs `-fstack-protector-all` which protects every
///   single frame).
///
/// Gated to embedded so hosted parity / perf baseline doesn't
/// shift. The proper `--target embedded` flag will eventually
/// replace the env-var gate.
///
/// Layer 4.2 (ARM MTE) is a separate flag added on a different
/// path (`-march=armv8.5-a+memtag`) since it's hardware-
/// gated; that's a follow-up.
fn apply_embedded_cc_hardening(cmd: &mut Command) {
    if env::var("INTENT_TARGET_EMBEDDED").ok().as_deref() != Some("1") {
        return;
    }
    cmd.arg("-fstack-protector-strong");
    // Layer 4.2 of `unsafe.md` — ARM MTE (Memory Tagging
    // Extension v8.5+). When the user opts in via
    // `INTENT_TARGET_MTE=1` AND the embedded gate is on, append
    // `-march=armv8.5-a+memtag` so hardware tags every pointer
    // with a 4-bit value and traps on mismatch. Catches
    // use-after-free + most buffer-overrun bugs at zero runtime
    // cost on the supported hardware (recent Cortex-A,
    // Apple Silicon).
    //
    // Held behind a second env var because the flag rejects on
    // non-ARM hosts (and most CI is x86-64) — accidentally
    // enabling MTE on x86 would fail every build. Once the
    // proper `--target <triple>` flag ships, MTE becomes
    // automatic for arm64 embedded targets and the env var
    // dance goes away.
    if env::var("INTENT_TARGET_MTE").ok().as_deref() == Some("1") {
        cmd.arg("-march=armv8.5-a+memtag");
    }
}

/// Cache directory for precompiled runtime-helper objects
/// (`sort_runtime.c`, `parallel_runtime.c`). These are static,
/// unchanging C sources embedded in the vanic binary itself
/// (`include_str!`) -- recompiling them from scratch on every
/// single `vanic build` is pure waste: measured directly, `gcc -O3`
/// on `sort_runtime.c` alone takes ~0.94s, roughly 55% of a typical
/// single-file build's ~1.7s wall time, even for programs that never
/// call `sort()`.
///
/// Correctness comes first here, per explicit instruction: this is
/// a cache, never a shortcut that can silently reuse a stale or
/// wrong object. `$XDG_CACHE_HOME` / `$HOME/.cache` / `%LOCALAPPDATA%`
/// (in that order) is where the cache lives; if none of those
/// resolve (e.g. `$HOME` unset in a stripped-down container), caching
/// is simply unavailable and every caller falls back to compiling
/// fresh every time -- fail OPEN to "always correct, possibly slow",
/// never fail closed to "fast but maybe wrong."
fn runtime_obj_cache_dir() -> Option<PathBuf> {
    if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("vanic").join("runtime-objs"));
        }
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            return Some(PathBuf::from(home).join(".cache").join("vanic").join("runtime-objs"));
        }
    }
    // Windows fallback -- $HOME isn't reliably set there.
    if let Ok(local) = env::var("LOCALAPPDATA") {
        if !local.is_empty() {
            return Some(PathBuf::from(local).join("vanic").join("runtime-objs"));
        }
    }
    None
}

/// Compile a static runtime-helper C source (`sort_runtime.c` /
/// `parallel_runtime.c`) into `out_obj_path`, transparently reusing
/// a cached object from a prior build when one exists for the exact
/// same (source content, compiler, compiler version, flags) tuple --
/// see `runtime_obj_cache_dir`'s doc comment for the correctness
/// contract this staleness check is built on.
///
/// The cache key is a hash over ALL of: the source text itself, the
/// resolved `cc` path, that compiler's own `--version` output (so a
/// system compiler upgrade invalidates old entries instead of
/// silently reusing objects from a different, possibly ABI-
/// incompatible toolchain), and the exact flags passed (which already
/// differ by host-vs-cross-target, so cross builds naturally get
/// their own cache entries with zero extra logic here). Every cache
/// HIT is double-checked against a plaintext `.key` sidecar holding
/// those same inputs verbatim, byte-for-byte, before the cached `.o`
/// is trusted -- belt-and-suspenders against a hash collision, which
/// is astronomically unlikely for this non-adversarial, low-
/// cardinality input space but cheap enough to rule out entirely
/// rather than merely hope against.
///
/// Any failure touching the cache itself (unwritable directory, a
/// racing writer, a partial file) falls back to a normal, correct
/// compile rather than erroring the build -- the cache is purely an
/// optimization, never a dependency. Concurrent `vanic build`
/// invocations computing the identical cache key can't corrupt it:
/// each writer independently produces a byte-identical object (same
/// deterministic compile of the same inputs) and installs it via
/// write-to-temp-then-`rename` (atomic on the same filesystem), so
/// whichever writer's rename lands last still leaves a fully valid
/// file, never a torn one.
///
/// `label` names this helper for the on-failure warning message
/// (matching the pre-caching wording exactly: "sort" /
/// "parallel-for"); `src_c_path` is a scratch path to write the
/// source into for the `cc` invocation (removed afterward). Returns
/// whether a usable object now exists at `out_obj_path`.
/// A best-effort machine identifier folded into the runtime-helper
/// cache key. Exists specifically to defend `-march=native` builds:
/// that flag bakes in the HOST CPU's instruction set at compile
/// time, so a cached object is only valid on the machine that
/// produced it -- if the cache directory were ever shared across
/// machines with different CPUs (a shared-home-dir fleet, a copied
/// `~/.cache`), reusing another machine's `-march=native` object
/// could crash with `SIGILL` on an unsupported instruction. Neither
/// `cc --version` nor the flags string capture that risk (two
/// different CPUs can easily run the identical compiler build). Not
/// a precise CPU fingerprint -- just enough to make "different
/// machine" reliably produce "different cache key" so a genuinely
/// wrong reuse can't happen; a false cache MISS here only costs one
/// extra compile, never correctness.
fn host_identity() -> String {
    if let Ok(h) = env::var("HOSTNAME") {
        if !h.is_empty() {
            return h;
        }
    }
    if let Ok(h) = env::var("COMPUTERNAME") {
        if !h.is_empty() {
            return h;
        }
    }
    if let Ok(out) = Command::new("hostname").output() {
        let h = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !h.is_empty() {
            return h;
        }
    }
    // No identity available -- degrades to "no cross-machine
    // protection" rather than failing; the cache still stays
    // correct on a single machine, which is the common case this
    // exists for.
    String::new()
}

fn compile_runtime_helper_cached(
    name: &str,
    label: &str,
    unresolved_desc: &str,
    source: &str,
    cc: &str,
    extra_args: &[&str],
    src_c_path: &Path,
    out_obj_path: &Path,
    cache_dir: Option<&Path>,
) -> bool {
    let cc_version = Command::new(cc)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let key_plain = format!(
        "name={name}\ncc={cc}\ncc_version={cc_version}\nflags={}\nhost={}\nsource_len={}\nsource={source}\n",
        extra_args.join(" "),
        host_identity(),
        source.len(),
    );
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key_plain.hash(&mut hasher);
    let key_hash = hasher.finish();

    if let Some(dir) = cache_dir {
        let obj_cache = dir.join(format!("{name}-{key_hash:016x}.o"));
        let key_cache = dir.join(format!("{name}-{key_hash:016x}.key"));
        if obj_cache.is_file() {
            if let Ok(cached_key) = fs::read_to_string(&key_cache) {
                if cached_key == key_plain && fs::copy(&obj_cache, out_obj_path).is_ok() {
                    return true;
                }
            }
            // Sidecar missing/mismatched, or the copy failed --
            // treat as a miss and fall through to a real compile
            // rather than trust an unverified object.
        }
    }

    let write_ok = fs::write(src_c_path, source).is_ok();
    if !write_ok {
        return false;
    }
    let cc_out = Command::new(cc)
        .args(extra_args)
        .arg(src_c_path)
        .arg("-o")
        .arg(out_obj_path)
        .output();
    let _ = fs::remove_file(src_c_path);
    let ok = match cc_out {
        Ok(o) if o.status.success() => true,
        Ok(o) => {
            eprintln!(
                "warning: {label} runtime compilation failed ({unresolved_desc} may be unresolved):\n{}",
                String::from_utf8_lossy(&o.stderr).trim_end()
            );
            false
        }
        Err(_) => false,
    };
    if ok {
        if let Some(dir) = &cache_dir {
            if fs::create_dir_all(dir).is_ok() {
                let pid = std::process::id();
                let obj_cache = dir.join(format!("{name}-{key_hash:016x}.o"));
                let key_cache = dir.join(format!("{name}-{key_hash:016x}.key"));
                let tmp_o = dir.join(format!("{name}-{key_hash:016x}.o.tmp-{pid}"));
                if fs::copy(out_obj_path, &tmp_o).is_ok() {
                    let _ = fs::rename(&tmp_o, &obj_cache);
                }
                let tmp_key = dir.join(format!("{name}-{key_hash:016x}.key.tmp-{pid}"));
                if fs::write(&tmp_key, &key_plain).is_ok() {
                    let _ = fs::rename(&tmp_key, &key_cache);
                }
            }
        }
    }
    ok
}

/// Puts a `target triple` line into emitted LLVM IR for a cross target
/// (`--target=<triple>`). Without it, `opt`/`llc` run on the IR use the
/// HOST's datalayout unless told the triple separately -- 64-bit pointers
/// on an x86-64 host, so on a 32-bit target every overflow check on
/// pointer arithmetic (`ptrtoint` to i64) stays unprovable. With the line,
/// both tools derive the target's own datalayout. Host builds (None) are
/// unchanged: no triple, so the .ll stays portable.
fn with_target_triple(ll: String, target: Option<&str>) -> String {
    let Some(triple) = target else { return ll };
    if triple.is_empty() || ll.contains("\ntarget triple = ") || ll.starts_with("target triple = ") {
        return ll;
    }
    let line = format!("target triple = \"{}\"\n", triple);
    match ll.find('\n') {
        Some(nl) if ll.starts_with("; ModuleID") => format!("{}{}{}", &ll[..=nl], line, &ll[nl + 1..]),
        _ => format!("{}{}", line, ll),
    }
}

/// Hosted (libc) 32-bit targets: 32-bit ARM / x86 Linux. Bare-metal ARM
/// (DhruvaOS) supplies its own runtime with vani's own signatures.
fn is_hosted_32bit_triple(t: &str) -> bool {
    let arm32 = (t.starts_with("arm") || t.starts_with("thumb")) && !t.starts_with("arm64");
    let x86_32 = t.starts_with("i386") || t.starts_with("i486") || t.starts_with("i586") || t.starts_with("i686");
    (arm32 || x86_32) && t.contains("linux")
}

/// 2026-12-25 (kosh `targets` CI, armhf): the IR declares libc's `size_t`
/// parameters and `ssize_t` results as i64. On a 32-bit target they are
/// 32-bit, so an i64 argument shifted the following arguments into other
/// registers (`realloc`'s size came from the wrong one: every growing Vec
/// crashed). Calls go through internal wrappers that narrow (or widen the
/// result); `snprintf` (varargs) is narrowed at each call site.
fn size_t_abi_32(ll: String) -> String {
    // (name, wrapper-signature, real declare, body)
    let wrappers: &[(&str, &str, &str)] = &[
        ("malloc", "declare noalias i8* @malloc(i32)",
         "define internal i8* @__v32_malloc(i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i8* @malloc(i32 %t)\n  ret i8* %r\n}"),
        ("calloc", "declare noalias i8* @calloc(i32, i32)",
         "define internal i8* @__v32_calloc(i64 %a, i64 %b) {\n  %x = trunc i64 %a to i32\n  %y = trunc i64 %b to i32\n  %r = call i8* @calloc(i32 %x, i32 %y)\n  ret i8* %r\n}"),
        ("realloc", "declare noalias i8* @realloc(i8*, i32)",
         "define internal i8* @__v32_realloc(i8* %p, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i8* @realloc(i8* %p, i32 %t)\n  ret i8* %r\n}"),
        ("memcpy", "declare i8* @memcpy(i8*, i8*, i32)",
         "define internal i8* @__v32_memcpy(i8* %d, i8* %s, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i8* @memcpy(i8* %d, i8* %s, i32 %t)\n  ret i8* %r\n}"),
        ("memmove", "declare i8* @memmove(i8*, i8*, i32)",
         "define internal i8* @__v32_memmove(i8* %d, i8* %s, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i8* @memmove(i8* %d, i8* %s, i32 %t)\n  ret i8* %r\n}"),
        ("memset", "declare i8* @memset(i8*, i32, i32)",
         "define internal i8* @__v32_memset(i8* %d, i32 %c, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i8* @memset(i8* %d, i32 %c, i32 %t)\n  ret i8* %r\n}"),
        ("memcmp", "declare i32 @memcmp(i8*, i8*, i32)",
         "define internal i32 @__v32_memcmp(i8* %a, i8* %b, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i32 @memcmp(i8* %a, i8* %b, i32 %t)\n  ret i32 %r\n}"),
        ("strncmp", "declare i32 @strncmp(i8*, i8*, i32)",
         "define internal i32 @__v32_strncmp(i8* %a, i8* %b, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i32 @strncmp(i8* %a, i8* %b, i32 %t)\n  ret i32 %r\n}"),
        ("qsort", "declare void @qsort(i8*, i32, i32, i32 (i8*, i8*)*)",
         "define internal void @__v32_qsort(i8* %b, i64 %n, i64 %w, i32 (i8*, i8*)* %f) {\n  %x = trunc i64 %n to i32\n  %y = trunc i64 %w to i32\n  call void @qsort(i8* %b, i32 %x, i32 %y, i32 (i8*, i8*)* %f)\n  ret void\n}"),
        ("setvbuf", "declare i32 @setvbuf(i8*, i8*, i32, i32)",
         "define internal i32 @__v32_setvbuf(i8* %f, i8* %b, i32 %m, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i32 @setvbuf(i8* %f, i8* %b, i32 %m, i32 %t)\n  ret i32 %r\n}"),
        ("read", "declare i32 @read(i32, i8*, i32)",
         "define internal i64 @__v32_read(i32 %fd, i8* %b, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i32 @read(i32 %fd, i8* %b, i32 %t)\n  %w = sext i32 %r to i64\n  ret i64 %w\n}"),
        ("write", "declare i32 @write(i32, i8*, i32)",
         "define internal i64 @__v32_write(i32 %fd, i8* %b, i64 %n) {\n  %t = trunc i64 %n to i32\n  %r = call i32 @write(i32 %fd, i8* %b, i32 %t)\n  %w = sext i32 %r to i64\n  ret i64 %w\n}"),
    ];
    let mut used: Vec<usize> = Vec::new();
    let mut out = String::with_capacity(ll.len() + 4096);
    let mut tmp = 0usize;
    for line in ll.lines() {
        let trimmed = line.trim_start();
        let is_decl = trimmed.starts_with("declare ");
        let mut l = line.to_string();
        if is_decl {
            // drop the old 64-bit declaration of a wrapped function
            if let Some(i) = wrappers.iter().position(|(n, _, _)| trimmed.contains(&format!("@{}(", n))) {
                if !used.contains(&i) { used.push(i); }
                continue;
            }
            if trimmed.contains("@snprintf(") {
                out.push_str("declare i32 @snprintf(i8*, i32, i8*, ...)\n");
                continue;
            }
        } else if !trimmed.starts_with("define ") {
            for (i, (n, _, _)) in wrappers.iter().enumerate() {
                let pat = format!("@{}(", n);
                if l.contains(&pat) {
                    l = l.replace(&pat, &format!("@__v32_{}(", n));
                    if !used.contains(&i) { used.push(i); }
                }
            }
            // snprintf(i8* A, i64 B, ...) -> narrow B in place
            if let Some(p) = l.find("(i8*, i64, i8*, ...) @snprintf(i8* ") {
                let after = &l[p + "(i8*, i64, i8*, ...) @snprintf(i8* ".len()..];
                if let Some(c) = after.find(", i64 ") {
                    let a = after[..c].to_string();
                    let rest = &after[c + ", i64 ".len()..];
                    if let Some(c2) = rest.find(',') {
                        let b = rest[..c2].to_string();
                        let tail = rest[c2..].to_string();
                        let t = format!("%__v32_sn{}", tmp);
                        tmp += 1;
                        let indent = &line[..line.len() - trimmed.len()];
                        out.push_str(&format!("{}{} = trunc i64 {} to i32\n", indent, t, b));
                        l = format!("{}(i8*, i32, i8*, ...) @snprintf(i8* {}, i32 {}{}", &l[..p], a, t, tail);
                    }
                }
            }
        }
        out.push_str(&l);
        out.push('\n');
    }
    for i in used {
        out.push_str(wrappers[i].1);
        out.push('\n');
        out.push_str(wrappers[i].2);
        out.push('\n');
    }
    out
}

/// Arguments for `opt` in `vanic build`: the optimization level, the
/// target triple for cross builds, and the CPU. The triple matters for
/// correctness, not only speed: vanic's IR carries no `target datalayout`,
/// so without `--mtriple` opt optimizes under the HOST's layout (64-bit
/// pointers, x86-64 alignments) while llc then lowers for the cross
/// target. With it, opt adopts the target's datalayout.
/// The host's target triple (`cc -dumpmachine`), once per process.
fn host_triple() -> Option<String> {
    static HOST: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let cc = cc.split_whitespace().next().unwrap_or("cc").to_string();
        Command::new(cc)
            .arg("-dumpmachine")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|t| !t.is_empty())
    })
    .clone()
}

fn opt_target_args(target: Option<&str>, mcpu: Option<&str>) -> Vec<String> {
    let mut args = vec!["-O3".to_string()];
    if let Some(triple) = target {
        args.push(format!("--mtriple={}", llvm_cross_triple(triple)));
    } else if let Some(host) = host_triple() {
        // 2026-12-31: a host build needs the host triple too. Without any
        // triple or datalayout opt folds sizes and field offsets under
        // LLVM's default layout (i64 aligned to 4 bytes), and llc then lays
        // the same structs out for x86-64: `struct { a: u8, b: i64, c: u8 }`
        // in a Box read garbage and overran its allocation.
        args.push(format!("--mtriple={}", host));
    }
    if let Some(cpu_name) = mcpu {
        args.push(format!("--mcpu={}", cpu_name));
    }
    args
}

/// 2026-12-25 (kosh `targets` CI): the bare `arm-*-gnueabihf` triple makes
/// LLVM pick a generic ARMv4 CPU without VFP. Debian/Ubuntu armhf's baseline
/// is ARMv7-A, so use that; an explicit `armv6-...`/`armv7-...` is kept.
fn llvm_cross_triple(triple: &str) -> String {
    if let Some(rest) = triple.strip_prefix("arm-") {
        if triple.ends_with("gnueabihf") {
            return format!("armv7-{}", rest);
        }
    }
    triple.to_string()
}

/// `llc` flags selecting the platform's standard ABI for hosted Linux
/// cross targets. Without them riscv64 objects used the soft-float ABI
/// (link failed: "failed to merge target specific data", `__adddf3`), and
/// armhf objects passed floats in integer registers (wrong results/crashes
/// against the hard-float libc).
fn linux_abi_llc_args(triple: &str) -> Vec<String> {
    let mut v = Vec::new();
    if triple.starts_with("riscv64") && triple.contains("linux") {
        v.push("-mattr=+m,+a,+f,+d,+c".to_string());
        v.push("-target-abi=lp64d".to_string());
    }
    if triple.ends_with("gnueabihf") {
        v.push("-float-abi=hard".to_string());
    }
    v
}

/// Returns true for target triples that target bare-metal / no-OS environments.
/// These triples have no C runtime, no kernel ABI, and cannot be JIT-run on the host.
///
/// BUG-124: the substring checks below (`"none"` / `"eabi"` / `"-elf"`) are a
/// proxy for "this is a freestanding microcontroller target" -- but "eabi"
/// also appears in a large family of REAL Linux userspace triples that use
/// the EABI calling convention (soft/hard float) while still having a full
/// OS and libc: `arm-unknown-linux-gnueabi`, `arm-unknown-linux-gnueabihf`,
/// `armv7-unknown-linux-gnueabihf`, ... (the Debian armel/armhf family --
/// Raspberry Pi OS 32-bit is exactly this). Before this fix,
/// `vanic build --target=arm-unknown-linux-gnueabi` (with a real, working
/// cross-toolchain + sysroot) took the bare-metal link branch -- which adds
/// no `-lm` at all -- and failed with `undefined reference to 'exp'/'erf'/
/// 'fmod'` for ANY program, since every vāṇी runtime unconditionally emits
/// math-helper functions that reference libm (same underlying gap BUG-112
/// fixed for the host-POSIX branch). Confirmed against a real
/// `arm-linux-gnueabi-gcc` + sysroot cross-toolchain. Checking for a real OS
/// component FIRST (before the freestanding-heuristic substrings) fixes
/// this: any triple naming an actual kernel/OS is never bare-metal,
/// regardless of its ABI suffix.
fn is_bare_metal_triple(triple: &str) -> bool {
    if triple.contains("linux") || triple.contains("darwin") || triple.contains("windows")
        || triple.contains("freebsd") || triple.contains("android")
    {
        return false;
    }
    triple.contains("none") || triple.contains("eabi") || triple.ends_with("-elf")
        || triple.contains("-unknown-elf")
}

/// Derive the cross-linker for a given LLVM target triple.
/// Priority: $CROSS_CC > <triple>-gcc (with "unknown-" stripped).
fn cross_cc_for_triple(triple: &str) -> String {
    if let Ok(cc) = env::var("CROSS_CC") {
        return cc;
    }
    // Strip "unknown-" which is conventional filler; most cross-toolchains
    // use the shorter form. e.g.:
    //   arm-unknown-none-eabi   → arm-none-eabi-gcc
    //   riscv32-unknown-none-elf → riscv32-none-elf-gcc (or riscv32-elf-gcc)
    //   aarch64-unknown-linux-gnu → aarch64-linux-gnu-gcc
    let prefix = triple.replace("-unknown-", "-");
    format!("{}-gcc", prefix)
}

/// Probe the system for a QEMU user-mode emulator suitable for `triple`.
/// Returns the binary name (e.g. "qemu-arm-static") if found on PATH,
/// or None if no emulator is available.
fn qemu_for_triple(triple: &str) -> Option<String> {
    // Extract the architecture prefix from the triple
    // arm-unknown-linux-gnueabihf → arm
    // aarch64-unknown-linux-gnu → aarch64
    // riscv64-unknown-linux-gnu → riscv64
    let arch = triple.split('-').next().unwrap_or("");
    // $QEMU_<ARCH> env var override
    let env_key = format!("QEMU_{}", arch.to_uppercase());
    if let Ok(q) = env::var(&env_key) {
        return Some(q);
    }
    // Common QEMU user-mode binary names
    let candidates = [
        format!("qemu-{}-static", arch),
        format!("qemu-{}", arch),
    ];
    for candidate in &candidates {
        if which_on_path(candidate) {
            return Some(candidate.clone());
        }
    }
    None
}

/// Map a bare-metal triple + board name to a `qemu-system-*` invocation.
///
/// Returns `(binary, args_before_kernel)` on success. The caller appends
/// `-kernel <elf_path>` before invoking.
///
/// Env-var override: `QEMU_SYSTEM_<ARCH>` (e.g. `QEMU_SYSTEM_ARM`) replaces
/// the binary name, which is useful in CI to pin an exact QEMU version.
fn board_to_qemu_cmd(
    triple: &str,
    machine: &str,
) -> Result<(String, Vec<String>), String> {
    let arch = triple.split('-').next().unwrap_or("");
    let (binary, extra): (&str, &[&str]) = match arch {
        "arm" | "thumbv6m" | "thumbv7m" | "thumbv7em" | "thumbv8m"
        | "thumbv6m-none-eabi" | "thumbv7m-none-eabi" | "thumbv7em-none-eabihf" => {
            ("qemu-system-arm", &["-nographic", "-semihosting"])
        }
        "aarch64" => ("qemu-system-aarch64", &["-nographic", "-semihosting"]),
        "riscv32" => ("qemu-system-riscv32", &["-nographic", "-bios", "none"]),
        "riscv64" => ("qemu-system-riscv64", &["-nographic", "-bios", "none"]),
        _ => {
            return Err(format!(
                "no QEMU system-mode emulator known for architecture '{}' \
                 (triple '{}'); supported: arm, aarch64, riscv32, riscv64",
                arch, triple
            ))
        }
    };
    // Allow CI / local override of the QEMU binary path.
    let env_key = format!("QEMU_SYSTEM_{}", arch.to_uppercase());
    let binary = env::var(&env_key).unwrap_or_else(|_| binary.to_string());
    let args: Vec<String> = std::iter::once("-machine".to_string())
        .chain(std::iter::once(machine.to_string()))
        .chain(extra.iter().map(|s| s.to_string()))
        .collect();
    Ok((binary, args))
}

/// Returns true if `name` resolves to an executable on PATH.
fn which_on_path(name: &str) -> bool {
    env::var_os("PATH")
        .map(|path_os| {
            env::split_paths(&path_os).any(|dir| {
                let full = dir.join(name);
                full.is_file()
                    || {
                        // On Unix, executable is signalled by the +x bit;
                        // on Windows, by the extension. Check existence only —
                        // if the binary is found we assume it is executable.
                        cfg!(target_os = "windows")
                            && [".exe", ".cmd", ".bat"].iter().any(|ext| {
                                dir.join(format!("{}{}", name, ext)).is_file()
                            })
                    }
            })
        })
        .unwrap_or(false)
}

/// Cross-compile via the LLVM backend for `triple` and run via QEMU user-mode.
/// Used for `vanic run --target=<linux-cross-triple>`.
fn run_program_llvm_target(
    path: &Path,
    big_o_mode: Option<vani::big_o::BigOMode>,
    triple: &str,
) -> Result<ExitCode, String> {
    // Build a temporary ELF in a temp dir
    let stem = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("program");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let elf_path = env::temp_dir().join(format!("vanic-{}-{}-{}.elf", stem, pid, nanos));
    if let Some(mode) = big_o_mode {
        if mode != vani::big_o::BigOMode::Off {
            let checked = compile_path_or_report(path)?;
            for (name, complexity) in vani::big_o::annotate_program(&checked.ir, mode) {
                eprintln!("  fn {}: {}", name, complexity);
            }
        }
    }
    build_program_llvm(path, Some(&elf_path), &[], Some(triple), None, None)?;
    // Try QEMU user-mode
    match qemu_for_triple(triple) {
        Some(qemu) => {
            let status = Command::new(&qemu)
                .arg(&elf_path)
                .status()
                .map_err(|e| format!("failed to invoke {}: {}", qemu, e))?;
            let _ = fs::remove_file(&elf_path);
            Ok(ExitCode::from(child_exit_code(&status) as u8))
        }
        None => {
            eprintln!(
                "note: ELF written to '{}' (no QEMU emulator found for '{}')",
                elf_path.display(),
                triple
            );
            eprintln!(
                "hint: install qemu-user-static and set QEMU_{} or add \
                 qemu-{}-static to PATH",
                triple.split('-').next().unwrap_or("ARCH").to_uppercase(),
                triple.split('-').next().unwrap_or("arch"),
            );
            Ok(ExitCode::from(1))
        }
    }
}

/// Build an ELF for a bare-metal target and run it via QEMU system-mode.
/// Used for `vanic run --target=<bare-metal-triple> --qemu-machine=<board>`.
fn run_bare_metal_qemu_system(
    path: &Path,
    big_o_mode: Option<vani::big_o::BigOMode>,
    triple: &str,
    machine: &str,
) -> Result<ExitCode, String> {
    let stem = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("program");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let elf_path = env::temp_dir().join(format!("vanic-{}-{}-{}.elf", stem, pid, nanos));
    if let Some(mode) = big_o_mode {
        if mode != vani::big_o::BigOMode::Off {
            let checked = compile_path_or_report(path)?;
            for (name, complexity) in vani::big_o::annotate_program(&checked.ir, mode) {
                eprintln!("  fn {}: {}", name, complexity);
            }
        }
    }
    build_program_llvm(path, Some(&elf_path), &[], Some(triple), None, None)?;
    let (binary, mut qemu_args) = board_to_qemu_cmd(triple, machine)?;
    qemu_args.push("-kernel".to_string());
    qemu_args.push(
        elf_path
            .to_str()
            .ok_or_else(|| "ELF path contains non-UTF-8 characters".to_string())?
            .to_string(),
    );
    let status = Command::new(&binary)
        .args(&qemu_args)
        .status()
        .map_err(|e| {
            let arch = triple.split('-').next().unwrap_or("arch").to_uppercase();
            format!(
                "failed to invoke '{}' (board '{}'): {}\n\
                 hint: install qemu-system-{} and set QEMU_SYSTEM_{} to \
                 override the binary path",
                binary,
                machine,
                e,
                triple.split('-').next().unwrap_or("arch"),
                arch,
            )
        })?;
    let _ = fs::remove_file(&elf_path);
    Ok(ExitCode::from(child_exit_code(&status) as u8))
}

fn temp_paths(source_path: &Path) -> (PathBuf, PathBuf) {
    let stem = source_path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("program");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let unique = format!("{}-{}-{}", stem, pid, nanos);
    let c_path = env::temp_dir().join(format!("vanic-{}.c", unique));
    let bin_path = env::temp_dir().join(format!("vanic-{}", unique));
    (c_path, bin_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emitted_ir_carries_cross_target_triple() {
        let ll = "; ModuleID = 'intent'\ndeclare i32 @putchar(i32)\n".to_string();
        let out = with_target_triple(ll.clone(), Some("armv6-none-eabi"));
        assert_eq!(out, "; ModuleID = 'intent'\ntarget triple = \"armv6-none-eabi\"\ndeclare i32 @putchar(i32)\n");
        // host build: unchanged; and never a second triple line
        assert_eq!(with_target_triple(ll.clone(), None), ll);
        assert_eq!(with_target_triple(out.clone(), Some("armv6-none-eabi")), out);
    }

    #[test]
    fn opt_gets_cross_target_triple() {
        // Cross build: opt must see the target triple, or it optimizes
        // under the host datalayout (64-bit pointers on x86-64 hosts).
        assert_eq!(
            opt_target_args(Some("armv6-none-eabi"), None),
            vec!["-O3", "--mtriple=armv6-none-eabi"]
        );
        assert_eq!(
            opt_target_args(Some("armv6-none-eabi"), Some("arm1176jzf-s")),
            vec!["-O3", "--mtriple=armv6-none-eabi", "--mcpu=arm1176jzf-s"]
        );
        // Host build: no triple (opt uses the host's), CPU native.
        // a host build also names the host triple (when cc reports one)
        let host = opt_target_args(None, Some("native"));
        assert_eq!(host.first().map(|s| s.as_str()), Some("-O3"));
        assert_eq!(host.last().map(|s| s.as_str()), Some("--mcpu=native"));
        assert!(host.len() == 2 || host[1].starts_with("--mtriple="), "{:?}", host);
        assert_eq!(llvm_cross_triple("arm-unknown-linux-gnueabihf"), "armv7-unknown-linux-gnueabihf");
        assert_eq!(llvm_cross_triple("armv6-unknown-linux-gnueabihf"), "armv6-unknown-linux-gnueabihf");
        assert_eq!(linux_abi_llc_args("riscv64-unknown-linux-gnu"), vec!["-mattr=+m,+a,+f,+d,+c", "-target-abi=lp64d"]);
        assert_eq!(linux_abi_llc_args("armv7-unknown-linux-gnueabihf"), vec!["-float-abi=hard"]);
        assert!(linux_abi_llc_args("aarch64-unknown-linux-gnu").is_empty());
        assert!(is_hosted_32bit_triple("arm-unknown-linux-gnueabihf"));
        assert!(is_hosted_32bit_triple("i686-unknown-linux-gnu"));
        assert!(!is_hosted_32bit_triple("armv6-none-eabi"));
        assert!(!is_hosted_32bit_triple("aarch64-unknown-linux-gnu"));
        let ll = size_t_abi_32("declare noalias i8* @realloc(i8*, i64)\n  %r = call i8* @realloc(i8* %p, i64 %n)\n  %s = call i32 (i8*, i64, i8*, ...) @snprintf(i8* %b, i64 64, i8* %f, i64 %v)\n".to_string());
        assert!(ll.contains("call i8* @__v32_realloc(i8* %p, i64 %n)") && ll.contains("declare noalias i8* @realloc(i8*, i32)"), "{}", ll);
        assert!(ll.contains("trunc i64 64 to i32") && ll.contains("@snprintf(i8* %b, i32 %__v32_sn0, i8* %f, i64 %v)"), "{}", ll);
    }

    #[test]
    fn bare_metal_triple_detection() {
        assert!(is_bare_metal_triple("arm-none-eabi"),
            "arm-none-eabi is bare metal");
        assert!(is_bare_metal_triple("riscv32-unknown-none-elf"),
            "riscv32-unknown-none-elf is bare metal");
        assert!(is_bare_metal_triple("thumbv7em-none-eabihf"),
            "thumbv7em-none-eabihf is bare metal (eabi)");
        assert!(!is_bare_metal_triple("aarch64-unknown-linux-gnu"),
            "aarch64-linux is not bare metal");
        assert!(!is_bare_metal_triple("x86_64-unknown-linux-musl"),
            "x86_64-musl is not bare metal");
        // BUG-124: these all contain "eabi" (part of the ABI suffix
        // "gnueabi"/"gnueabihf"), which the old heuristic treated as
        // a bare-metal signal -- but they're all real Linux userspace
        // targets with a full OS + libc (the Debian armel/armhf
        // family; Raspberry Pi OS 32-bit is exactly this). Confirmed
        // against a real `arm-linux-gnueabi-gcc` + sysroot: before
        // this fix, `vanic build --target=arm-unknown-linux-gnueabi`
        // failed to link ANY program with `undefined reference to
        // 'exp'` (the bare-metal branch adds no `-lm`).
        assert!(!is_bare_metal_triple("arm-unknown-linux-gnueabi"),
            "arm-linux-gnueabi is a real Linux target, not bare metal");
        assert!(!is_bare_metal_triple("arm-unknown-linux-gnueabihf"),
            "arm-linux-gnueabihf is a real Linux target, not bare metal");
        assert!(!is_bare_metal_triple("armv7-unknown-linux-gnueabihf"),
            "armv7-linux-gnueabihf is a real Linux target, not bare metal");
        // Genuinely bare-metal EABI triples must still classify correctly
        // (the fix must not weaken detection for the triples it already
        // got right).
        assert!(is_bare_metal_triple("arm-unknown-none-eabi"),
            "arm-unknown-none-eabi is still bare metal");
    }

    #[test]
    fn cross_cc_derivation() {
        // Ensure CROSS_CC is not set so we test the fallback path.
        std::env::remove_var("CROSS_CC");
        assert_eq!(
            cross_cc_for_triple("arm-none-eabi"),
            "arm-none-eabi-gcc"
        );
        assert_eq!(
            cross_cc_for_triple("aarch64-unknown-linux-gnu"),
            "aarch64-linux-gnu-gcc",
            "unknown- must be stripped from the toolchain prefix"
        );
        assert_eq!(
            cross_cc_for_triple("riscv32-unknown-none-elf"),
            "riscv32-none-elf-gcc"
        );
    }

    /// Unique per-test scratch dir under the system temp dir --
    /// avoids cross-test interference under `cargo test`'s default
    /// parallel execution without needing any env-var mutation
    /// (`compile_runtime_helper_cached` takes its cache dir as an
    /// explicit parameter for exactly this reason).
    fn fresh_test_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vanic-runtime-cache-test-{}-{}-{}",
            label,
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        ));
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    const TINY_C_SRC: &str = "int vanic_cache_test_fn(void) { return 0; }\n";

    #[test]
    fn runtime_helper_cache_hit_avoids_recompiling() {
        let scratch = fresh_test_dir("hit");
        let cache_dir = scratch.join("cache");
        let out1 = scratch.join("out1.o");
        let src1 = scratch.join("src1.c");
        let ok1 = compile_runtime_helper_cached(
            "t", "t", "t", TINY_C_SRC, "gcc", &["-O0", "-c"], &src1, &out1,
            Some(&cache_dir),
        );
        assert!(ok1, "first (cold) compile should succeed");
        let cached_bytes = fs::read(&out1).expect("out1 written");
        assert!(!cached_bytes.is_empty(), "compiled object must be non-empty");

        // Second call: identical inputs, but `src_c_path` now points
        // inside a directory that doesn't exist. If this falls
        // through to a real compile it MUST fail (fs::write to a
        // missing directory errors) -- a `true` result here can only
        // mean the cache-hit path was taken and the real compiler
        // was never invoked.
        let out2 = scratch.join("out2.o");
        let broken_src2 = scratch.join("no-such-dir").join("src2.c");
        let ok2 = compile_runtime_helper_cached(
            "t", "t", "t", TINY_C_SRC, "gcc", &["-O0", "-c"], &broken_src2, &out2,
            Some(&cache_dir),
        );
        assert!(
            ok2,
            "second call must succeed via cache hit even though its \
             src_c_path is unwritable -- a real compile attempt here \
             would have failed"
        );
        assert_eq!(
            fs::read(&out2).expect("out2 written"),
            cached_bytes,
            "cache-hit object must be byte-identical to the original compile"
        );

        let _ = fs::remove_dir_all(&scratch);
    }

    #[test]
    fn runtime_helper_cache_key_differs_by_flags() {
        let scratch = fresh_test_dir("flags");
        let cache_dir = scratch.join("cache");
        for (i, opt) in ["-O0", "-O2"].iter().enumerate() {
            let ok = compile_runtime_helper_cached(
                "t",
                "t",
                "t",
                TINY_C_SRC,
                "gcc",
                &[opt, "-c"],
                &scratch.join(format!("src{i}.c")),
                &scratch.join(format!("out{i}.o")),
                Some(&cache_dir),
            );
            assert!(ok, "compile with {opt} should succeed");
        }
        let cached_objs: Vec<_> = fs::read_dir(&cache_dir)
            .expect("cache dir exists")
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().map(|x| x == "o").unwrap_or(false))
            .collect();
        assert_eq!(
            cached_objs.len(),
            2,
            "different flags must produce two DISTINCT cache entries, \
             never collide/reuse each other's object: {:?}",
            cached_objs.iter().map(|e| e.path()).collect::<Vec<_>>()
        );
        let _ = fs::remove_dir_all(&scratch);
    }

    #[test]
    fn runtime_helper_cache_rejects_mismatched_sidecar() {
        let scratch = fresh_test_dir("mismatch");
        let cache_dir = scratch.join("cache");
        let out1 = scratch.join("out1.o");
        let src1 = scratch.join("src1.c");
        assert!(compile_runtime_helper_cached(
            "t", "t", "t", TINY_C_SRC, "gcc", &["-O0", "-c"], &src1, &out1,
            Some(&cache_dir),
        ));
        // Corrupt every .key sidecar in the cache dir so it can never
        // match a freshly-computed key_plain again.
        for entry in fs::read_dir(&cache_dir).expect("cache dir exists") {
            let path = entry.expect("dir entry").path();
            if path.extension().map(|x| x == "key").unwrap_or(false) {
                fs::write(&path, "corrupted-does-not-match-anything\n")
                    .expect("overwrite sidecar");
            }
        }
        // Same cache dir, same key-relevant inputs, but src_c_path
        // now points at an unwritable location -- if the corrupted
        // sidecar is (correctly) NOT trusted, this call falls through
        // to a real compile attempt, which fails, so the overall
        // result must be `false`.
        let out2 = scratch.join("out2.o");
        let broken_src2 = scratch.join("no-such-dir").join("src2.c");
        let ok2 = compile_runtime_helper_cached(
            "t", "t", "t", TINY_C_SRC, "gcc", &["-O0", "-c"], &broken_src2, &out2,
            Some(&cache_dir),
        );
        assert!(
            !ok2,
            "a mismatched .key sidecar must never be trusted, even \
             when a same-named .o file exists in the cache"
        );
        let _ = fs::remove_dir_all(&scratch);
    }

    #[test]
    fn runtime_helper_cache_none_falls_back_to_direct_compile() {
        // cache_dir = None (the "$HOME unset, no cache location"
        // case) must still compile correctly every time -- fail
        // OPEN to always-correct, never silently skip compiling.
        let scratch = fresh_test_dir("none");
        let out1 = scratch.join("out1.o");
        let src1 = scratch.join("src1.c");
        let ok = compile_runtime_helper_cached(
            "t", "t", "t", TINY_C_SRC, "gcc", &["-O0", "-c"], &src1, &out1, None,
        );
        assert!(ok, "compile without a cache dir must still succeed");
        assert!(!fs::read(&out1).expect("out1 written").is_empty());
        let _ = fs::remove_dir_all(&scratch);
    }

    #[test]
    fn board_to_qemu_cmd_arm_lm3s6965evb() {
        std::env::remove_var("QEMU_SYSTEM_ARM");
        let (bin, args) = board_to_qemu_cmd("arm-none-eabi", "lm3s6965evb").unwrap();
        assert_eq!(bin, "qemu-system-arm");
        assert!(
            args.contains(&"-machine".to_string()),
            "args must include -machine: {:?}",
            args
        );
        assert!(
            args.contains(&"lm3s6965evb".to_string()),
            "args must include board name: {:?}",
            args
        );
        assert!(
            args.contains(&"-semihosting".to_string()),
            "ARM boards must include -semihosting: {:?}",
            args
        );
    }

    #[test]
    fn board_to_qemu_cmd_riscv32_sifive_e() {
        std::env::remove_var("QEMU_SYSTEM_RISCV32");
        let (bin, args) = board_to_qemu_cmd("riscv32-unknown-none-elf", "sifive_e").unwrap();
        assert_eq!(bin, "qemu-system-riscv32");
        assert!(
            args.contains(&"-machine".to_string()),
            "args must include -machine: {:?}",
            args
        );
        assert!(
            args.contains(&"sifive_e".to_string()),
            "args must include board name: {:?}",
            args
        );
        assert!(
            args.contains(&"-bios".to_string()) && args.contains(&"none".to_string()),
            "RISC-V boards must include -bios none: {:?}",
            args
        );
    }

    #[test]
    fn board_to_qemu_cmd_thumbv7em() {
        std::env::remove_var("QEMU_SYSTEM_THUMBV7EM");
        let (bin, args) = board_to_qemu_cmd("thumbv7em-none-eabihf", "mps2-an385").unwrap();
        assert_eq!(bin, "qemu-system-arm", "thumb triples map to qemu-system-arm");
        assert!(args.contains(&"mps2-an385".to_string()));
        assert!(args.contains(&"-semihosting".to_string()));
    }

    #[test]
    fn board_to_qemu_cmd_unknown_arch_errors() {
        let result = board_to_qemu_cmd("mips32-unknown-none-elf", "malta");
        assert!(result.is_err(), "unknown arch must produce an error");
        let msg = result.unwrap_err();
        assert!(
            msg.contains("mips32"),
            "error must name the unknown arch: {}",
            msg
        );
    }

    #[test]
    fn parse_run_args_qemu_machine_eq_form() {
        let args: Vec<String> = vec![
            "vanic".into(),
            "run".into(),
            "prog.vani".into(),
            "--target=arm-none-eabi".into(),
            "--qemu-machine=lm3s6965evb".into(),
        ];
        let (_, _, _, target, machine) = parse_run_args(&args, 3).unwrap();
        assert_eq!(target.as_deref(), Some("arm-none-eabi"));
        assert_eq!(machine.as_deref(), Some("lm3s6965evb"));
    }

    #[test]
    fn parse_run_args_qemu_machine_space_form() {
        let args: Vec<String> = vec![
            "vanic".into(),
            "run".into(),
            "prog.vani".into(),
            "--target=riscv32-unknown-none-elf".into(),
            "--qemu-machine".into(),
            "sifive_e".into(),
        ];
        let (_, _, _, target, machine) = parse_run_args(&args, 3).unwrap();
        assert_eq!(target.as_deref(), Some("riscv32-unknown-none-elf"));
        assert_eq!(machine.as_deref(), Some("sifive_e"));
    }

    // Regression test for the bug this gate exists to prevent:
    // neither SSA backend recognizes `f64_to_str_fixed`, and
    // their `TypedExprKind::Call` lowering has no error path for
    // an unrecognized builtin name — it silently assumes "must
    // be a user function" and mangles the callee to `fn_<name>`,
    // producing a program that fails at LLVM-verify / link time
    // (undefined symbol) instead of at compile time. Without the
    // `ssa_*_extra_reject` gate below, `vanic run` / `vanic build`
    // (which prefer the SSA path) would silently emit that broken
    // call; only `compile_to_c` / `compile_to_llvm` (used by the
    // lib.rs test suite, which call the tree backends directly)
    // would catch it. Asserts both CLI-facing paths route through
    // the tree backends instead, which do implement it.
    #[test]
    fn f64_to_str_fixed_falls_back_to_tree_backends_from_ssa_dispatch() {
        let source = r#"
            fn main() -> i64 {
              let s: OwnedStr = f64_to_str_fixed(3.14159, 2);
              print s;
              return 0;
            }
        "#;
        let checked = vani::compile(source).expect("f64_to_str_fixed must type-check");

        let ll = emit_llvm_via_ssa(&checked.ir);
        assert!(
            ll.contains("call i8* @intent_f64_to_str_fixed("),
            "SSA-LLVM dispatch must fall back to tree-LLVM's intent_f64_to_str_fixed, got:\n{}",
            ll
        );
        assert!(
            !ll.contains("@fn_f64_to_str_fixed"),
            "must not silently mangle f64_to_str_fixed as a user function call"
        );

        let c = emit_c_via_ssa(&checked.ir);
        assert!(
            c.contains("intent_f64_to_str_fixed("),
            "SSA-C dispatch must fall back to tree-C's intent_f64_to_str_fixed, got:\n{}",
            c
        );
    }

    // BUG-1 regression test: same class of gap as the f64_to_str_fixed
    // one above, for `stdin_read_line`/`file_read_line`. Without the
    // `stmt_calls_file_line_read` gate, `vanic run`/`vanic build` would
    // silently mangle `stdin_read_line()` to `@fn_stdin_read_line` /
    // `fn_stdin_read_line` via the SSA path's "assume user function"
    // fallback, failing at link time instead of compile time.
    #[test]
    fn stdin_read_line_falls_back_to_tree_backends_from_ssa_dispatch() {
        let source = r#"
            fn main() -> i64 {
              let s: OwnedStr = stdin_read_line();
              print s;
              return 0;
            }
        "#;
        let checked = vani::compile(source).expect("stdin_read_line must type-check");

        let ll = emit_llvm_via_ssa(&checked.ir);
        assert!(
            ll.contains("call i8* @intent_stdin_read_line("),
            "SSA-LLVM dispatch must fall back to tree-LLVM's intent_stdin_read_line, got:\n{}",
            ll
        );
        assert!(
            !ll.contains("@fn_stdin_read_line"),
            "must not silently mangle stdin_read_line as a user function call"
        );

        let c = emit_c_via_ssa(&checked.ir);
        assert!(
            c.contains("intent_stdin_read_line("),
            "SSA-C dispatch must fall back to tree-C's intent_stdin_read_line, got:\n{}",
            c
        );
    }
}
