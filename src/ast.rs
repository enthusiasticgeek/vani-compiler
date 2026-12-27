use crate::span::Span;
use std::fmt;

thread_local! {
    /// Names of structs declared with at least one non-Copy field
    /// (in v1, that means an `OwnedStr` field — other affine field
    /// types are still rejected at struct-decl time). Populated by
    /// the checker before any `Type::is_copy()` calls fire so that
    /// `Type::Struct(name)` correctly reports `false` for affine
    /// aggregates. Backends emit per-field free calls when one of
    /// these structs is dropped.
    pub(crate) static STRUCT_NON_COPY_REGISTRY: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Reset and repopulate the non-Copy-struct registry. Called once
/// per `check_program` after the struct registry is built.
pub fn set_non_copy_structs<I: IntoIterator<Item = String>>(names: I) {
    STRUCT_NON_COPY_REGISTRY.with(|cell| {
        let mut set = cell.borrow_mut();
        set.clear();
        set.extend(names);
    });
}

/// True when `name` was registered as a struct with non-Copy
/// fields. Consulted by `Type::is_copy()` for `Type::Struct`.
pub fn struct_has_non_copy_field(name: &str) -> bool {
    STRUCT_NON_COPY_REGISTRY.with(|cell| cell.borrow().contains(name))
}

thread_local! {
    /// Names of structs that directly own a `Box<Self>` (optionally
    /// through one layer of single-payload-per-variant enum
    /// wrapping, e.g. `Option<Box<Self>>`) — the "linked list / tree
    /// node" shape. BUG-97 (task #39, 2026-08-03).
    ///
    /// Populated by the checker once struct/enum decls are known.
    /// Consulted by both backends' scope-exit Drop emission: for a
    /// struct in this set, dropping a `Box<Struct>` (whether a bare
    /// local, a struct field, or an enum payload) must NOT inline-
    /// recurse into the struct's own fields the way a plain nested
    /// `Type::Struct` field does — that recursion is only safe for
    /// non-self-referential (DAG-shaped) structs, since the
    /// generator would need to emit infinitely much C/LLVM text to
    /// inline-unroll a cycle. Instead, both backends emit ONE
    /// generated, iterative (heap-worklist-based, not native-call-
    /// recursive) "deep drop" function per box-recursive struct type
    /// and call that function at all three drop sites.
    pub(crate) static BOX_RECURSIVE_STRUCTS_REGISTRY: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Reset and repopulate the box-recursive-struct registry. Called
/// once per `check_program` after struct/enum decls are validated.
pub fn set_box_recursive_structs<I: IntoIterator<Item = String>>(names: I) {
    BOX_RECURSIVE_STRUCTS_REGISTRY.with(|cell| {
        let mut set = cell.borrow_mut();
        set.clear();
        set.extend(names);
    });
}

/// True when `name` was registered as directly owning a `Box<Self>`
/// (see `BOX_RECURSIVE_STRUCTS_REGISTRY`'s doc comment).
pub fn struct_is_box_recursive(name: &str) -> bool {
    BOX_RECURSIVE_STRUCTS_REGISTRY.with(|cell| cell.borrow().contains(name))
}

thread_local! {
    /// Names of enums declared with at least one non-Copy
    /// payload type (in v1, that means an `OwnedStr` payload).
    /// Populated by the checker so `Type::Enum(name)` reports
    /// `false` from `is_copy()` for affine aggregates.
    /// Backends emit per-variant free calls when one of these
    /// enums is dropped. T1.3 + T1.2 phase 2b.
    pub(crate) static ENUM_NON_COPY_REGISTRY: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

pub fn set_non_copy_enums<I: IntoIterator<Item = String>>(names: I) {
    ENUM_NON_COPY_REGISTRY.with(|cell| {
        let mut set = cell.borrow_mut();
        set.clear();
        set.extend(names);
    });
}

pub fn enum_has_non_copy_payload(name: &str) -> bool {
    ENUM_NON_COPY_REGISTRY.with(|cell| cell.borrow().contains(name))
}

thread_local! {
    /// (interface_name, concrete_type_name) pairs that have an
    /// `implement Iface for T { … }` declared. Populated by the
    /// checker before any `dyn Iface` coercion check fires.
    /// Consulted by `coerce_checked` to validate
    /// `let d: dyn Iface = t;`-style assignments. Epic A
    /// Phase 2 (closure #221).
    pub(crate) static IFACE_IMPL_REGISTRY: std::cell::RefCell<std::collections::HashSet<(String, String)>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

pub fn set_iface_impls<I: IntoIterator<Item = (String, String)>>(pairs: I) {
    IFACE_IMPL_REGISTRY.with(|cell| {
        let mut set = cell.borrow_mut();
        set.clear();
        set.extend(pairs);
    });
}

pub fn iface_impl_exists(iface: &str, type_name: &str) -> bool {
    IFACE_IMPL_REGISTRY.with(|cell| {
        cell.borrow().contains(&(iface.to_string(), type_name.to_string()))
    })
}

thread_local! {
    /// Per-interface method signatures: iface_name →
    /// Vec<(method_name, param_tys_including_self, return_ty)>.
    /// Populated by the checker before any `obj.method()`
    /// dispatch on a `dyn Iface` value fires. Phase 2b
    /// dispatch consults this to validate the call site and
    /// resolve its return type; codegen Phase 3 will reuse
    /// the same registry to lay out vtable slots in
    /// declaration order.
    pub(crate) static IFACE_METHOD_REGISTRY: std::cell::RefCell<std::collections::HashMap<String, Vec<(String, Vec<Type>, Type)>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn set_iface_methods<I: IntoIterator<Item = (String, Vec<(String, Vec<Type>, Type)>)>>(entries: I) {
    IFACE_METHOD_REGISTRY.with(|cell| {
        let mut map = cell.borrow_mut();
        map.clear();
        for (iface, methods) in entries {
            map.insert(iface, methods);
        }
    });
}

pub fn iface_method_lookup(iface: &str, method: &str) -> Option<(usize, Vec<Type>, Type)> {
    IFACE_METHOD_REGISTRY.with(|cell| {
        let map = cell.borrow();
        let methods = map.get(iface)?;
        let (idx, (_, params, ret)) = methods
            .iter()
            .enumerate()
            .find(|(_, (n, _, _))| n == method)?;
        Some((idx, params.clone(), ret.clone()))
    })
}

thread_local! {
    /// Closure #243: registry of private module items, keyed
    /// by mangled name (`<mod>__priv__<item>`) → source-form
    /// path (`<mod>::<item>`). Populated by
    /// `flatten_modules_in_program`. Consulted by the
    /// checker's unknown-name diagnostic to surface a clearer
    /// "private item 'mod::item'" message when the user tried
    /// to reach a private item from outside its module.
    pub(crate) static PRIVATE_MODULE_ITEMS: std::cell::RefCell<std::collections::HashMap<String, String>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn set_private_module_items<I: IntoIterator<Item = (String, String)>>(entries: I) {
    PRIVATE_MODULE_ITEMS.with(|cell| {
        let mut map = cell.borrow_mut();
        map.clear();
        for (mangled, source_path) in entries {
            map.insert(mangled, source_path);
        }
    });
}

/// Given a user-facing path like `math::double` that the parser
/// converted to `math__double` but doesn't exist in the
/// signature/type tables, check whether the same name with the
/// private-item separator (`math__priv__double`) is registered.
/// Returns the source-form path if so. Used by the
/// unknown-name diagnostic in the checker.
pub fn lookup_private_item(parser_form_mangled: &str) -> Option<String> {
    // The parser-form mangled name has at most one `__` between
    // module and item (no extra `priv` segment). If the name
    // contains `__`, split into mod and item and look up the
    // private form.
    let parts: Vec<&str> = parser_form_mangled.splitn(2, "__").collect();
    if parts.len() != 2 {
        return None;
    }
    let priv_mangled = format!("{}__priv__{}", parts[0], parts[1]);
    PRIVATE_MODULE_ITEMS.with(|cell| cell.borrow().get(&priv_mangled).cloned())
}

thread_local! {
    /// L23 fix (2026-07-22, see `docs/v1_limitations.md`): registry
    /// of `pub(kosh)` module items, keyed by mangled name
    /// (`<mod>__kosh__<item>`) -> source-form path (`<mod>::<item>`).
    /// Mirrors `PRIVATE_MODULE_ITEMS` exactly, one tier up: a
    /// `pub(kosh)` item is reachable via a bare intra-module
    /// reference (same as `pub`/private both already are) but NOT
    /// via any externally-written qualified path -- the mangled name
    /// the parser produces for an external `mod::item` reference
    /// (`mod__item`) never matches `mod__kosh__item`, so it's
    /// naturally unreachable from outside, the same trick
    /// `__priv__` already used for plain-private items. Populated by
    /// `flatten_modules_in_program`. Consulted by the checker's
    /// unknown-name diagnostic for a clearer message than a bare
    /// "unknown function".
    pub(crate) static KOSH_MODULE_ITEMS: std::cell::RefCell<std::collections::HashMap<String, String>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn set_kosh_module_items<I: IntoIterator<Item = (String, String)>>(entries: I) {
    KOSH_MODULE_ITEMS.with(|cell| {
        let mut map = cell.borrow_mut();
        map.clear();
        for (mangled, source_path) in entries {
            map.insert(mangled, source_path);
        }
    });
}

/// Same trick as `lookup_private_item`, one tier up: reconstruct the
/// `pub(kosh)` mangled form (`mod__kosh__item`) from the parser-form
/// external reference (`mod__item`) and check whether it's registered.
pub fn lookup_kosh_item(parser_form_mangled: &str) -> Option<String> {
    let parts: Vec<&str> = parser_form_mangled.splitn(2, "__").collect();
    if parts.len() != 2 {
        return None;
    }
    let kosh_mangled = format!("{}__kosh__{}", parts[0], parts[1]);
    KOSH_MODULE_ITEMS.with(|cell| cell.borrow().get(&kosh_mangled).cloned())
}

pub fn iface_methods_for(iface: &str) -> Option<Vec<(String, Vec<Type>, Type)>> {
    IFACE_METHOD_REGISTRY.with(|cell| cell.borrow().get(iface).cloned())
}

pub fn all_iface_names() -> Vec<String> {
    IFACE_METHOD_REGISTRY.with(|cell| {
        let mut names: Vec<String> = cell.borrow().keys().cloned().collect();
        names.sort();
        names
    })
}

thread_local! {
    /// Per-interface impl list in declaration order: iface_name
    /// → Vec<type_name>. Populated alongside the impl pair set
    /// so Phase 3 codegen can iterate (iface, type) pairs in
    /// stable order without HashSet noise.
    pub(crate) static IFACE_IMPLS_LIST: std::cell::RefCell<std::collections::HashMap<String, Vec<String>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn set_iface_impls_list<I: IntoIterator<Item = (String, Vec<String>)>>(entries: I) {
    IFACE_IMPLS_LIST.with(|cell| {
        let mut map = cell.borrow_mut();
        map.clear();
        for (iface, types) in entries {
            map.insert(iface, types);
        }
    });
}

pub fn impls_for_iface(iface: &str) -> Vec<String> {
    IFACE_IMPLS_LIST.with(|cell| cell.borrow().get(iface).cloned().unwrap_or_default())
}

/// 2026-12-26: a closure whose only capture is one of these is "word env":
/// the captured value travels inside the closure value's own 64-bit `env`
/// field (packed by the constructor, unpacked by the trampoline), so no
/// environment block is allocated at all -- nothing to free even when the
/// closure escapes (`fn mk(k: i64) -> Closure(..) { .. return f; }`).
pub(crate) fn closure_env_word(t: &Type) -> bool {
    matches!(
        t,
        Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32 | Type::U64
            | Type::Bool | Type::F32 | Type::F64 | Type::Str | Type::Ref(_) | Type::RefMut(_)
    )
}

thread_local! {
    /// Type names whose `implement Drop for T` declares
    /// `fn drop(self: mut ref T) -> i64` (epic C). The
    /// by-ref form lets the user run cleanup BEFORE the
    /// auto-emitted per-field drop pass; the value form
    /// (default) suppresses per-field drops to avoid the
    /// double-free pattern. Populated alongside the rest
    /// of the impl registries.
    pub(crate) static USER_DROP_BY_REF: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// Arc 5c — registry of synthesized closure builders.
    /// Key: magic-call name `__intent_make_closure_<N>`. Value:
    /// `(trampoline_fn_name, env_struct_name, capture_types,
    /// closure_args, closure_ret)`. The lift pass pushes one
    /// entry per captured anon-fn binding; the checker reads
    /// the entry to type-check the magic call as
    /// `Type::Closure(args, ret)`; the backends read it again
    /// to emit closure-struct construction.
    pub(crate) static CLOSURE_MAKE_REGISTRY: std::cell::RefCell<std::collections::HashMap<String, (String, String, Vec<Type>, Vec<Type>, Type)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// L5: affine closure registry — keyed by binding name; value is
    /// (env_struct_name, non_copy_fields: Vec<(field_name, field_type)>).
    /// Populated by the lambda-lift pass whenever any captured binding
    /// has a non-Copy type. The C backend uses this to:
    ///   1. Allocate the env struct on the heap (not in a static slot).
    ///   2. Emit a scope-exit Drop that conditionally frees the env.
    ///   3. Emit env-save + free after each indirect call.
    pub(crate) static CLOSURE_AFF_REGISTRY: std::cell::RefCell<std::collections::HashMap<String, (String, Vec<(String, Type)>)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// BUG-155 (2026-08-09): `CLOSURE_AFF_REGISTRY` is keyed by the
    /// LOCAL binding name a closure literal was directly constructed
    /// at (populated by `lambda_lift_program`, which runs once, over
    /// the whole program, before any function body is type-checked).
    /// A closure that ESCAPES via a function's return value and gets
    /// bound to a DIFFERENT name in the caller (`let say_hi =
    /// make_greeter(...);`) was never registered under `say_hi` at
    /// all, so its heap-allocated env struct leaked at the caller's
    /// scope exit -- confirmed via a systematic ASan/LeakSanitizer
    /// sweep (round 8). This registry closes that gap: function name
    /// -> the name of the affine-closure-registered LOCAL variable
    /// its body returns (when it returns one directly as a bare
    /// `Var`). Populated once, right after `lambda_lift_program`
    /// (so every function's own closure literals are already
    /// registered in `CLOSURE_AFF_REGISTRY` by the time this runs --
    /// no ordering dependence on which function gets type-checked
    /// first). Consulted when checking `let x = some_fn(...);` where
    /// `some_fn`'s return type is `Closure(..)`, to also register
    /// `x` in `CLOSURE_AFF_REGISTRY` under the SAME env-struct-name/
    /// fields as whatever `some_fn` itself returns.
    pub(crate) static FN_RETURN_VAR_NAME: std::cell::RefCell<std::collections::HashMap<String, String>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// L5: set of env struct names whose closure binding has non-Copy
    /// captures. The C constructor checks this to choose malloc vs
    /// static __thread allocation.
    pub(crate) static CLOSURE_AFF_ENV_SET: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// BUG-12 fix (2026-07-26): the current function's own parameter
    /// names, set once by `check_function` right before it checks that
    /// function's body, read by scope-escape checks that need "is this
    /// binding a parameter of the function being checked right now" but
    /// don't have `&Function` threaded to where they live (e.g. `push`'s
    /// check in `check_push_builtin`, reached via `check_call`, which is
    /// called from many places that don't carry `function`). A parameter
    /// is safe to store through a `mut ref` target (its referent lives in
    /// the caller's frame, same as whatever the `mut ref` points at); an
    /// ordinary local isn't, regardless of lexical depth -- see BUG-9's
    /// fix in `check_one_stmt` (which reads `function.params` directly,
    /// since it already has `function` in scope) for the same rule
    /// applied to `FieldAssign`. Avoids threading a new parameter through
    /// `check_call` and its many call sites, mirroring how
    /// `CLOSURE_MAKE_REGISTRY` and friends already carry per-compile
    /// ambient context via thread-locals rather than a wider signature
    /// change.
    pub(crate) static CURRENT_FN_PARAMS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// BUG-158 (2026-08-10): the current function's own name, set
    /// alongside `CURRENT_FN_PARAMS` right before its body is
    /// checked. Read by `reject_owned_str_escape_into_field` (in
    /// checker.rs), which needs "is this a `__poll_*` function" but
    /// is called from `check_expr`'s `StructLit` arm, which doesn't
    /// have `&Function` in scope (only `check_one_stmt`'s arms do).
    /// Same one-at-a-time-never-concurrent overwrite rationale as
    /// `CURRENT_FN_PARAMS`.
    pub(crate) static CURRENT_FN_NAME: std::cell::RefCell<String> =
        std::cell::RefCell::new(String::new());
    /// Arc 8 v3.1 Phase 1 — registry of synthesized async-fn
    /// state machines. Each entry is a `(StructDecl, Function)`
    /// pair: the per-async-fn task struct + its companion
    /// `__poll_<name>` function. parse_function pushes one
    /// entry per v3.1-eligible async fn; parse_program flushes
    /// the registry into Program.structs + Program.functions
    /// at end-of-parse. Linear-body-only in this phase; control
    /// flow / affine types come in Phases 2-3.
    pub(crate) static V31_TASK_REGISTRY: std::cell::RefCell<Vec<(StructDecl, Function)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Arc 8 v3.1 Phase 3c/3e — registry of enum decls visible
    /// to the v3.1 desugar. Populated by parse_program as enum
    /// decls are parsed; consulted by `v31_default_init_expr`
    /// to find the first variant suitable for default-init of an
    /// enum local in the task struct constructor.
    ///
    /// Maps `enum_name → Vec<(variant_name, payload_types)>` in
    /// declaration order. Empty `payload_types` means unit variant
    /// (preferred for default-init since the synthesizer can emit
    /// a simple FieldAccess). Phase 3e extends to payloaded
    /// variants by recursing into each payload type's own
    /// default-init.
    pub(crate) static V31_ENUM_REGISTRY: std::cell::RefCell<std::collections::HashMap<String, Vec<(String, Vec<Type>)>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// Arc 8 v3.1 Phase 3d — registry of struct decls visible to
    /// the v3.1 desugar. Populated by parse_program as struct
    /// decls are parsed; consulted by `v31_default_init_expr` to
    /// synthesize a per-field default-init StructLit for a struct
    /// local in the task struct constructor.
    ///
    /// Maps `struct_name → Vec<(field_name, field_type)>` in
    /// declaration order. The default-init only succeeds if EVERY
    /// field type is itself v31-allowed; recursive (a struct can
    /// hold another struct provided that inner struct's fields
    /// are also v31-allowed transitively).
    pub(crate) static V31_STRUCT_REGISTRY: std::cell::RefCell<std::collections::HashMap<String, Vec<(String, Type)>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn set_user_drop_by_ref<I: IntoIterator<Item = String>>(names: I) {
    USER_DROP_BY_REF.with(|cell| {
        let mut set = cell.borrow_mut();
        set.clear();
        set.extend(names);
    });
}

pub fn user_drop_is_by_ref(type_name: &str) -> bool {
    USER_DROP_BY_REF.with(|cell| cell.borrow().contains(type_name))
}

pub fn ifaces_implemented_by(type_name: &str) -> std::collections::HashSet<String> {
    IFACE_IMPL_REGISTRY.with(|cell| {
        cell.borrow()
            .iter()
            .filter_map(|(iface, ty)| {
                if ty == type_name { Some(iface.clone()) } else { None }
            })
            .collect()
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub intents: Vec<Intent>,
    pub functions: Vec<Function>,
    pub uses: Vec<Use>,
    /// User-declared record types. Order is declaration order
    /// (matters for codegen so a struct's fields can reference
    /// previously-declared structs). Refines T1.2.
    pub structs: Vec<StructDecl>,
    /// User-declared enum types. T1.3.
    pub enums: Vec<EnumDecl>,
    /// User-declared interfaces. T1.5.
    pub interfaces: Vec<InterfaceDecl>,
    /// `implement <Iface> for <Type> { … }` blocks. T1.5.
    pub impls: Vec<ImplDecl>,
    /// Top-level `const NAME: T = expr;` declarations. v1
    /// only accepts literal initializers + Copy types. T4.15.
    pub consts: Vec<ConstDecl>,
    /// Top-level `type Name = Type;` aliases. Resolved at
    /// check time — backends never see the alias name.
    /// T4.15 (alias half).
    pub type_aliases: Vec<TypeAlias>,
    /// `methods on TypeName { fn … { … } … }` blocks. The
    /// checker hoists each method into the regular
    /// function table with name mangled as
    /// `<TypeName>_<methodName>`. T1.2 phase 2a.
    pub methods_blocks: Vec<MethodsBlock>,
    /// `module name { items… }` blocks (closure #242). Each
    /// module groups a set of items behind a namespace so
    /// `module::item` references work from outside the
    /// module. Items inside default to private; `pub` exports
    /// them. The checker walks modules at the start of
    /// type-checking, mangles every item name to
    /// `<module>::<item>`, registers it in the global
    /// signature/type maps, and records visibility for the
    /// resolution layer. Top-level items (not inside any
    /// `module`) stay globally visible — no back-compat break.
    pub modules: Vec<ModuleDecl>,
    /// `use foo::bar;` import declarations (closure #245).
    /// Each entry introduces `bar` as an alias for the
    /// mangled `foo__bar` in the surrounding file. The
    /// checker resolves these during the module-flattening
    /// pre-pass: build a `bar → foo__bar` map, then walk
    /// top-level item bodies rewriting bare references.
    pub use_paths: Vec<UsePath>,
}

/// `module foo { fn bar() -> i64 { … } pub struct Point {…} }`
/// — closure #242 namespace declaration. v1 carries only
/// top-level items (no nested modules); the parser will reject
/// `module a { module b { … } }`. The checker flattens this
/// into the existing `Program::functions` / `structs` / etc.
/// with mangled names.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleDecl {
    pub name: String,
    pub name_span: Span,
    pub functions: Vec<Function>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub interfaces: Vec<InterfaceDecl>,
    pub impls: Vec<ImplDecl>,
    pub consts: Vec<ConstDecl>,
    pub type_aliases: Vec<TypeAlias>,
    pub methods_blocks: Vec<MethodsBlock>,
    /// Closure #248: nested module declarations. A module
    /// can contain other modules, building up the
    /// `outer::inner::leaf` path hierarchy. The checker
    /// recursively flattens — items in `outer::inner` get
    /// mangled to `outer__inner__name`.
    pub modules: Vec<ModuleDecl>,
    /// Module-local `use foo::bar;` imports — closure #256.
    /// Scoped to this module's body (NOT inherited by nested
    /// child modules, NOT visible from outside). The checker
    /// folds these into the per-module `qualify` map so bare
    /// references inside the module body resolve to the
    /// aliased mangled name. Top-level `use` paths live on
    /// `Program::use_paths` and are applied independently.
    /// v1 admits single-item, brace-list, and `as`-renamed
    /// forms here; glob `use foo::*;` inside a module is
    /// deferred (it needs the full post-flatten name set).
    pub use_paths: Vec<UsePath>,
    /// Parallel to each field above; `true` if the item is
    /// `pub` (exported). Top-level items have no entry here —
    /// they're globally visible by default. Index ordering
    /// matches the corresponding Vec.
    pub visibility: ModuleVisibility,
    pub span: Span,
}

/// Per-item-list visibility bitmaps for a `ModuleDecl`.
/// Indices align with the same-named Vec in `ModuleDecl`.
///
/// The `_pub` arrays mean "visible outside this module" — true
/// for both plain `pub` and `pub(kosh)`. The parallel
/// `_kosh_only` arrays (closure #258) mark items written as
/// `pub(kosh)` — meaning "exported within this kosh but NOT
/// through the kosh boundary into external dependents". Today
/// vāṇī compiles a single kosh at a time, so the
/// `_kosh_only` bit has no observable effect — both
/// flavors behave identically. The bit is preserved so that
/// when the future kosh boundary lands (the package manager
/// arc — see TODO.md item #10), existing `pub(kosh)`
/// annotations start being enforced without source rewrites.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleVisibility {
    pub functions_pub: Vec<bool>,
    pub functions_kosh_only: Vec<bool>,
    pub structs_pub: Vec<bool>,
    pub structs_kosh_only: Vec<bool>,
    pub enums_pub: Vec<bool>,
    pub enums_kosh_only: Vec<bool>,
    pub interfaces_pub: Vec<bool>,
    pub interfaces_kosh_only: Vec<bool>,
    pub impls_pub: Vec<bool>,
    pub impls_kosh_only: Vec<bool>,
    pub consts_pub: Vec<bool>,
    pub consts_kosh_only: Vec<bool>,
    pub type_aliases_pub: Vec<bool>,
    pub type_aliases_kosh_only: Vec<bool>,
    pub methods_blocks_pub: Vec<bool>,
    pub methods_blocks_kosh_only: Vec<bool>,
    /// Parallel visibility for nested modules.
    pub modules_pub: Vec<bool>,
    pub modules_kosh_only: Vec<bool>,
}

/// `methods on Point { fn dist(self: Point) -> i64 { … } }`
/// — group of methods attached to a concrete type. T1.2.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodsBlock {
    pub for_type: Type,
    pub for_type_span: Span,
    pub methods: Vec<Function>,
    pub span: Span,
}

/// `type Coord = (i64, i64);` — a name for an existing
/// type. v1 rejects recursive aliases and forward
/// references. T4.15.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeAlias {
    pub name: String,
    pub name_span: Span,
    pub target: Type,
    pub span: Span,
}

/// `const PI: f64 = 3.14159;` — compile-time constant value
/// scoped to the whole program. T4.15.
#[derive(Clone, Debug, PartialEq)]
pub struct ConstDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: Type,
    pub value: Expr,
    pub span: Span,
    /// DHDL v0.1 MVP: `#[mmio(size=N)]` before this `const`
    /// declares the const's own literal value as the base
    /// address of a memory-mapped I/O region `N` bytes wide.
    /// The whole-program checker collects every tagged const
    /// and rejects pairwise address-range overlap. `None` for
    /// an ordinary const.
    pub mmio_size: Option<u64>,
    /// Span of the `#[mmio(...)]` attribute itself, used so
    /// overlap diagnostics point at the attribute rather than
    /// the whole const declaration.
    pub mmio_attr_span: Option<Span>,
    /// `static NAME: [u8; N];` (2026-12-01): `Some(N)` -- not a value
    /// but N bytes of zero-initialised, 16-byte-aligned module-level
    /// storage; `NAME` reads as the storage's address (i64), used with
    /// the mmio_read/write builtins. `None` for an ordinary const.
    pub static_bytes: Option<u64>,
    /// `static NAME: [u8; N] = [b0, b1, ...];` (2026-12-01): initial bytes
    /// (at most N; the rest are zero). None = zero-initialised.
    pub static_init: Option<Vec<u8>>,
    /// `#[no_mangle] static NAME: ...` (2026-12-01): the storage is a
    /// global symbol named exactly NAME, so assembly can address it.
    pub static_export: bool,
    /// `#[align(N)] static ...` (2026-12-01): alignment in bytes (a power of
    /// two); None = the default 16. E.g. a DMA control block needs 32.
    pub static_align: Option<u64>,
}

/// `#[repr(...)]` layout attribute on a struct declaration.
/// Parsed from `#[repr(C)]` or `#[repr(packed)]`.
#[derive(Clone, Debug, PartialEq)]
pub enum ReprAttr {
    /// `#[repr(C)]` — field order and alignment match the C ABI for
    /// the target. The C backend already emits fields in declaration
    /// order, so this is a no-op there; the LLVM backend emits a
    /// standard (non-packed) `type { ... }` which also matches C
    /// layout on all supported targets.
    C,
    /// `#[repr(packed)]` — no inter-field padding. C backend emits
    /// `__attribute__((packed))`; LLVM backend emits `<{ ... }>`.
    Packed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructDecl {
    pub name: String,
    pub name_span: Span,
    /// Optional generic type parameters, e.g. `struct Pair<A, B>
    /// { first: A, second: B }`. Empty for monomorphic
    /// declarations. Closure #281 — mirrors fn-generics from
    /// closure #99 / #100. The monomorphization pre-pass walks
    /// every use-site, collects the concrete type arguments,
    /// emits a fully-typed monomorphized `StructDecl` per
    /// instantiation. Generic structs themselves are never
    /// emitted to the backends.
    pub type_params: Vec<String>,
    pub fields: Vec<StructField>,
    pub span: Span,
    /// Optional `#[repr(C)]` / `#[repr(packed)]` layout attribute.
    pub repr: Option<ReprAttr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructField {
    pub name: String,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumDecl {
    pub name: String,
    pub name_span: Span,
    /// Optional generic type parameters, e.g. `enum
    /// Option<T> { Some(T), None }` or `enum Result<T, E> {
    /// Ok(T), Err(E) }`. Empty for monomorphic enums.
    /// Closure #281 — mirrors fn-generics from closure #99.
    /// Use-sites trigger monomorphization in the pre-pass.
    pub type_params: Vec<String>,
    pub variants: Vec<EnumVariant>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumVariant {
    pub name: String,
    pub name_span: Span,
    /// Payload type list. Empty for payload-less variants
    /// (`Red`, `Green`, `None`). Single-element for tuple-1
    /// variants (`Some(T)`, `Ok(T)`). Multi for tuple-N
    /// (`Err(code: i64, msg: String)` → represented as
    /// positional types, names land in phase 2b). T1.3 phase 2a.
    pub payload: Vec<Type>,
}

/// `interface Cmp { fn cmp(self, other: ref Self) returns i64; }`
/// Declares abstract methods that types can opt into via
/// `implement Cmp for Point { … }`. Phase 2 adds optional
/// default bodies and blanket impls.
#[derive(Clone, Debug, PartialEq)]
pub struct InterfaceDecl {
    pub name: String,
    pub name_span: Span,
    pub methods: Vec<InterfaceMethod>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InterfaceMethod {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub return_type: Type,
    pub span: Span,
    /// Phase 2: optional default body. If `Some`, an `implement`
    /// block that omits this method inherits the default body.
    /// The body is declared with the same parameter names as
    /// declared in the interface signature.
    pub default_body: Option<Vec<Stmt>>,
}

/// `implement Cmp for Point { fn cmp(self, other: ref Self) returns i64 { … } }`
/// Binds an interface's methods to a concrete type. T1.5.
/// Phase 2: `type_params` and `where_clauses` enable blanket impls.
#[derive(Clone, Debug, PartialEq)]
pub struct ImplDecl {
    pub interface_name: String,
    /// Type parameters for blanket impls: `implement<T> Iface for Wrapper<T>`.
    /// Empty for concrete impls.
    pub type_params: Vec<String>,
    /// Bounds on blanket impl type params: `where T is Iface`.
    pub where_clauses: Vec<WhereClause>,
    pub for_type: Type,
    pub methods: Vec<Function>,
    pub span: Span,
    /// Closure #246: the module name this impl was declared
    /// inside, or `None` for a top-level impl. Populated by
    /// `flatten_modules_in_program`. Consulted by the orphan-
    /// rule check in `hoist_impls_into_functions`: an impl
    /// must be in the same module as either its interface or
    /// its for-type (or all three must be top-level).
    pub home_module: Option<String>,
}

/// `where T is Cmp` — interface bound on a generic type
/// parameter. v1 allows one bound per parameter; phase 2
/// may lift to `T is Cmp + Hash`. T1.5.
#[derive(Clone, Debug, PartialEq)]
pub struct WhereClause {
    pub type_param: String,
    pub interface_name: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub path: String,
    pub span: Span,
}

/// `use foo::bar;` and friends. Closure #245 introduced the
/// single-item form; #247 added the multi-item brace list
/// (`use foo::{a, b};`); #253 added the glob (`use foo::*;`)
/// — `item == "*"` is the sentinel the checker expands to all
/// direct public children of `foo` at flatten time. #254 added
/// the optional `as <local>` rename suffix (single-item and
/// per-entry brace-list both honor it) plus a collision
/// diagnostic when two imports bind the same local name. The
/// checker rewrites bare references in top-level fn bodies as
/// the mangled name `foo__bar` (or the matching private form
/// `foo__priv__bar` for intra-module references — but
/// path-imports from OUTSIDE the module can only target public
/// items by construction, since private items can't form a
/// valid source-level path).
#[derive(Clone, Debug, PartialEq)]
pub struct UsePath {
    pub module: String,
    pub item: String,
    /// Optional local rename — `use foo::bar as baz;` binds
    /// `baz` to `foo__bar` instead of `bar`. None for plain
    /// imports. Closure #254 — lets users resolve name
    /// collisions between two modules exporting the same
    /// leaf, and gives code a clearer local name without
    /// re-using the (possibly conflicting) original.
    pub alias: Option<String>,
    /// `pub use foo::bar;` inside a module re-exports `bar`
    /// under the current module's namespace — external
    /// callers reach the imported item via `<this_mod>::bar`
    /// (or its `as`-renamed name). Closure #257. Only
    /// meaningful for use-paths inside `module { }` bodies;
    /// at the top level we accept the syntax for symmetry
    /// but it's currently a no-op (re-export to what?
    /// awaits the future kosh boundary).
    pub is_pub: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Intent {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    /// Type-parameter names declared after the fn name —
    /// `fn first<T>(...)` puts `["T"]` here. Empty for
    /// non-generic functions. v1 has no bounds; T1.5 adds
    /// `where T is Cmp` constraints. T1.4.
    pub type_params: Vec<String>,
    /// `where T is Cmp` clauses on a generic function. Empty
    /// for non-bounded generics or non-generic fns. T1.5.
    pub where_clauses: Vec<WhereClause>,
    pub params: Vec<Param>,
    pub return_type: Type,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
    /// Set by the parser when the function declaration was written
    /// `pure fn name(...)`. The checker enforces a side-effect-free
    /// body: no `print`, no IndexAssign, no consuming Vec mutators,
    /// and no call to a non-pure function. Calls from a `parallel
    /// for` body must target a pure function — the absence of
    /// shared mutable state then proves data-race freedom.
    pub is_pure: bool,
    /// Closure #286: optional recursion-depth bound from
    /// `#[bounded(N)]` attribute. When set, codegen wraps the
    /// fn body in a thread-local depth counter — increments
    /// on entry, decrements on exit, aborts if the counter
    /// exceeds N. `None` for unbounded fns (the common case).
    pub recursion_bound: Option<u64>,
    /// T1.2 of the safety-standard alignment arc: set by the
    /// parser when the function declaration is annotated
    /// `#[no_heap]`. The post-check pass walks the call graph
    /// transitively from this function and rejects any path
    /// that reaches a heap-allocating builtin (Vec / Pool /
    /// Region / HashMap / unsafe_alloc / etc.). MISRA C 2012
    /// Rule 21.3 alignment. Also flipped on globally when the
    /// env var `INTENT_NO_HEAP=1` is set, treating every
    /// function as if it had the attribute.
    pub no_heap: bool,
    /// T2.3 of the safety-standard alignment arc: set by the
    /// parser when the function declaration is annotated
    /// `#[no_float]`. The post-check pass walks the function
    /// body + transitive callees and rejects any expression
    /// of type f32 / f64. Some certification levels disallow
    /// floating-point in critical paths (deterministic
    /// timing, no IEEE-754 corner cases on a target without
    /// an FPU). Composable with other safety primitives.
    pub no_float: bool,
    /// XL2: set when the function is annotated `#[test]`. The
    /// `vanic test` subcommand collects these fns, synthesises
    /// a test-runner main, and compiles+runs the combined program.
    /// Test fns must take no parameters and return `i64` (0 = pass).
    pub is_test: bool,
    /// Test-fw Phase C (2026-08-14): set when the function is
    /// annotated `#[should_panic]`, stacked alongside `#[test]`
    /// (`#[should_panic]` alone, without `#[test]`, is a checker
    /// error -- meaningless on its own). Inverts `vanic test`'s
    /// pass/fail rule for this one test: PASS iff the synthesized
    /// process exits non-zero (any `assert`/runtime-trap counts, not
    /// a specific exit code -- mirrors Rust's own "any panic counts"
    /// `#[should_panic]` semantics rather than requiring the test
    /// author to know this project's internal exit-code taxonomy),
    /// FAIL with "test did not panic as expected" if it exits 0.
    pub is_should_panic: bool,
    /// T2.4 of the safety-standard alignment arc: set by the
    /// parser when the function declaration is annotated
    /// `#[no_nan]`. Rejects builtins DEFINED to produce IEEE-754
    /// NaN as part of their error contract: `f64_nan` (explicit
    /// NaN literal) and `vec_kth_smallest` on Vec<f64> (uses
    /// quiet NaN as the out-of-bounds sentinel). Implied by
    /// `#[asil_d]`, `#[do178c_level_a]`, `#[iec_61508_sil3]`,
    /// `#[iec_61508_sil4]`. Composable with `#[no_float]`.
    pub no_nan: bool,
    /// T2.5 of the safety-standard alignment arc: set by the
    /// parser when the function declaration is annotated
    /// `#[no_recursion]`. Strict variant of the existing
    /// `#[bounded(0)]` — explicitly rejects any self-call or
    /// mutual-recursion cycle. Composable with `#[no_heap]`
    /// for ASIL-D-style fns.
    pub no_recursion: bool,
    /// T2.2 of the safety-standard alignment arc: set by the
    /// parser when the function declaration is annotated
    /// `#[interrupt]`. Composite expanding to the constraint
    /// set required for an ISR body: no heap allocation, no
    /// recursion, no mutex_lock / condvar_wait (would block),
    /// no task spawn (ISRs can't fork worker threads), no
    /// parallel-for. Composable with other primitives — the
    /// union of constraints applies.
    pub interrupt: bool,
    /// S-14: set when the function is annotated `#[inline]`.
    /// The stack-depth analyser (`stack_depth.rs`) treats inlined callees as
    /// contributing their local bytes directly to the caller's frame (no
    /// separate frame push) rather than as a full call frame on the stack.
    /// This matches LLVM / Clang semantics: truly inlined functions have zero
    /// additional activation-record overhead.
    pub inline: bool,
    /// S-20: optional ISR priority level from `#[interrupt(priority=N)]`.
    /// Lower N = higher urgency (NVIC convention: priority 0 is highest).
    /// When set, the preemption checker verifies that any resource accessed
    /// by this ISR is also safe to access from ISRs at equal or lower
    /// priority, flagging unguarded shared-variable accesses. `None` when
    /// `#[interrupt]` is bare (no priority specified) or the function is
    /// not an ISR.
    pub interrupt_priority: Option<u32>,
    /// When true (`#[no_mangle]`), both codegen backends emit this
    /// function using its literal vāṇī name — no `intent_` prefix,
    /// no Unicode escaping — so linker scripts and assembly startup
    /// code can reference it by exact name (`Reset_Handler`, `_start`,
    /// `HardFault_Handler`). Composable with `#[interrupt]`.
    pub no_mangle: bool,
    /// When `Some(s)` (`#[link_section = "s"]`), both codegen backends
    /// place this function in linker section `s`. Emits
    /// `__attribute__((section("s")))` in C and `section "s"` in LLVM IR.
    /// Required for interrupt vector tables and boot code at fixed
    /// addresses.
    pub link_section: Option<String>,
    /// Safety-standard composite tag — names the standard the
    /// function is intended to be compliant with. The parser
    /// expands the tag into the primitive set the standard
    /// requires (currently: `no_heap` + `no_recursion`;
    /// expands as Tier 3 primitives land). The string is
    /// preserved so the deviations extractor can populate the
    /// `target_standard` column on each row.
    ///
    /// Recognized values (case-sensitive, the attribute name
    /// as written in source):
    /// - `"misra_c_2012"` — MISRA C 2012 alignment
    /// - `"asil_d"` — ISO 26262 ASIL-D
    /// - `"do178c_level_a"` — DO-178C Level A (avionics)
    /// - `"iec_62304_class_c"` — IEC 62304 Class C (medical)
    /// - `"iec_61508_sil3"` — IEC 61508 SIL-3 (industrial)
    /// - `"iec_61508_sil4"` — IEC 61508 SIL-4 (industrial, strictest)
    /// - `"autosar_ap"` — AUTOSAR Adaptive Platform
    ///
    /// `None` for fns with no composite tag.
    pub safety_standard: Option<String>,
    /// T3.1 of the safety-standard alignment arc: optional
    /// per-function stack budget in bytes. Set when the function
    /// declaration is annotated `#[bounded_stack(bytes=N)]`. The
    /// post-check pass runs `stack_depth::compute_stack_depths`
    /// from this function as entry-point and rejects if the
    /// computed worst-case frame depth (or UNBOUNDED) exceeds
    /// the bound. Required by ASIL-D for any critical-path
    /// function (no unbounded stack growth). Composable with
    /// `#[bounded(N)]` — the recursion bound caps frame copies,
    /// the bounded_stack bound caps the total.
    pub bounded_stack: Option<u64>,
    /// T3.2 of the safety-standard alignment arc: optional
    /// per-function worst-case execution time budget in cycles.
    /// Set when the function is annotated `#[wcet(cycles=N)]`.
    /// The post-check pass walks the function body with a
    /// conservative cycle model (every stmt ~ 1 cycle, calls ~ 10
    /// cycles, loops multiplied by their bound when constant,
    /// UNBOUNDED otherwise) and rejects the program when the
    /// estimate exceeds N or returns UNBOUNDED. DO-178C Level A
    /// timing requirement. V1 is a coarse over-estimator —
    /// real WCET analysis requires architecture-specific timing
    /// models, deferred.
    pub wcet_cycles: Option<u64>,
    /// Task #245 of the RTOS true-compliance sweep (2026-09-18),
    /// closing BUG-233's own explicitly-deferred remainder: a real,
    /// per-function stack-cost annotation for `extern "C"` function
    /// declarations, so `stack_depth`'s call-graph walk can use an
    /// accurate measured value instead of the flat
    /// `FRAME_OVERHEAD_BYTES` (32) conservative default every
    /// unresolvable (extern) callee was charged after BUG-233's own
    /// fix. Set when the declaration is annotated
    /// `#[stack_cost(bytes=N)]` -- semantic-checked to only be legal
    /// on an `extern "C" fn` (meaningless, and a build error, on an
    /// ordinary function whose real cost the checker already computes
    /// from its own body). A caller supplies this from a real
    /// measurement of the hand-written assembly's own frame size, not
    /// a guess -- see `stack_depth.rs`'s own header comment for the
    /// full design and BUG-233's original write-up for why this
    /// wasn't done immediately (real new API surface, not rushed).
    pub stack_cost_bytes: Option<u64>,
    /// T3.4 of the safety-standard alignment arc: set when the
    /// function is annotated `#[deterministic_timing]`. The
    /// post-check pass walks the function body and rejects any
    /// construct whose execution time depends on input values:
    /// `if` arms with unequal cycle estimates, `while` loops,
    /// `match` arms with unequal cycles, ForIter (collection
    /// iteration with unknown length). DO-178C Level A timing-
    /// determinism rule. Composable with `#[wcet]`, `#[no_heap]`,
    /// and the other primitives.
    pub deterministic_timing: bool,
    /// When true (`#[vectorize]`), the LLVM backend attaches
    /// `!llvm.loop.vectorize.enable i1 true` + `!llvm.loop.vectorize.width`
    /// metadata to every while-loop back-edge in this function, forcing
    /// LLVM to attempt vectorization even for loops it would otherwise
    /// leave scalar (e.g. short trip-count or ambiguous aliasing).
    /// Has no effect on the C backend (which delegates to the C compiler's
    /// own auto-vectorizer flags). Composable with all other attributes.
    pub vectorize: bool,
    /// Closure #269: FFI marker. Set when the parser saw
    /// `extern "C" fn name(...) -> R;` — a body-less
    /// declaration of an externally-linked C-ABI symbol.
    /// The checker registers the signature and skips body
    /// validation entirely. The codegen emits `declare RET
    /// @<name>` (no `fn_` prefix) so the bare C symbol is
    /// linked. The body Vec is always empty when is_extern
    /// is true. Effects analysis treats extern fns as
    /// impure-by-default (rejected from `pure fn` and
    /// `parallel for` bodies).
    pub is_extern: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    /// Source-byte span of the parameter's name identifier
    /// only (no surrounding type annotation or punctuation).
    /// LSP features (semantic tokens, goto-def) use this to
    /// highlight / navigate to the parameter precisely.
    pub name_span: Span,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Bool,
    /// Immutable, NUL-terminated string. Borrowed (Copy) pointer
    /// to either a static string literal or an `OwnedStr`'s
    /// underlying buffer. Always safe to pass and re-use; can be
    /// compared with `==`/`<`/etc. (via `strcmp`) and queried with
    /// `len(s)`.
    Str,
    /// Owned, heap-allocated, NUL-terminated string. Produced by
    /// the `+` concat operator on `Str` operands; affine (single-
    /// use) and freed at scope exit unless moved/consumed.
    /// Implicit borrow to `Str` is not yet implemented — pass to
    /// `Str` parameters via the same value when both forms are
    /// acceptable.
    OwnedStr,
    Array {
        element: Box<Type>,
        length: u64,
    },
    /// `[T]`: a run of `T` with a runtime length, only ever behind a
    /// reference (`ref [T]` / `mut ref [T]`); lowered as a
    /// `{ pointer, length }` pair. See docs/slices_design.md.
    Slice(Box<Type>),
    Vec(Box<Type>),
    /// `vec128<T>` — a 128-bit SIMD vector holding lane-count(T) elements of
    /// type T. Lane counts: i8/u8 → 16, i16/u16 → 8, i32/u32/f32 → 4,
    /// i64/u64/f64 → 2. T must be a numeric scalar (no Bool, Str, Vec, …).
    /// Copy semantics (lives in a register). Lowers to `<N x T>` in LLVM IR
    /// and `__attribute__((vector_size(16)))` in C.
    Vec128(Box<Type>),
    /// `vec256<T>` — 256-bit SIMD register (AVX2 / SVE-256 / RVV-256).
    /// Lane counts: i8/u8→32, i16/u16→16, i32/u32/f32→8, i64/u64/f64→4.
    /// Copy semantics. Lowers to `<N x T>` in LLVM IR and
    /// `__attribute__((vector_size(32)))` in C.
    Vec256(Box<Type>),
    /// `vec512<T>` — 512-bit SIMD register (AVX-512 / SVE-512 / RVV VLEN=512).
    /// Lane counts: i8/u8→64, i16/u16→32, i32/u32/f32→16, i64/u64/f64→8.
    /// Copy semantics. Lowers to `<N x T>` in LLVM IR and
    /// `__attribute__((vector_size(64)))` in C.
    Vec512(Box<Type>),
    /// Tuple `(T1, T2, …, Tn)` — fixed-size heterogeneous product.
    /// v1 caps `n` at 4 elements, all elements must be `Copy`, and
    /// the only way to extract is destructuring let
    /// (`let (a, b) = pair;`). Refines T1.1. Non-Copy elements and
    /// `.0` field access are tracked as follow-ups.
    Tuple(Vec<Type>),
    /// User-declared record type. Nominal — equality is by
    /// name, not shape. The struct's fields live in the
    /// program-level `StructDecl` registry; the checker
    /// looks them up by name. v1 caps at 1..=64 fields, all
    /// fields must be `Copy`, and there's no field-update
    /// syntax (`p.x = …` is rejected). Refines T1.2.
    Struct(String),
    /// User-declared enum (tagged union). v1 ships payload-
    /// less variants only; payload variants land in T1.3
    /// phase 2. The enum's variants live in the program-level
    /// `EnumDecl` registry keyed by name. Refines T1.3.
    Enum(String),
    /// Closure #281: parse-time generic instantiation of a
    /// user-declared struct or enum. `Apply { name: "Result",
    /// args: [I64, OwnedStr] }` represents the type
    /// `Result<i64, OwnedStr>` before monomorphization. The
    /// pre-checker monomorphization pass walks every type in
    /// the program, finds each `Apply`, generates a
    /// monomorphic `StructDecl` / `EnumDecl` with a mangled
    /// name (`Result__i64__OwnedStr`), and replaces `Apply`
    /// with `Struct(mangled)` / `Enum(mangled)`. The
    /// backends never see `Type::Apply`.
    Apply { name: String, args: Vec<Type> },
    /// Type parameter — placeholder filled in at
    /// monomorphization. Only ever appears inside a generic
    /// function's signature / body during checking; by the
    /// time the typed IR reaches the backends every
    /// `Type::Param` has been substituted with a concrete
    /// type. Refines T1.4.
    Param(String),
    Ref(Box<Type>),
    RefMut(Box<Type>),
    /// Handle to a spawned `task <name> { … }`. Affine: each
    /// handle must be consumed by exactly one `join <name>;` in
    /// the same block. v1 has no payload — `Task` is structural
    /// only — so the type is non-parametric.
    Task,
    /// `Task<R>` — handle to a spawned `task <fn>(args...)`
    /// expression that calls a real `pure fn` on a new thread and
    /// carries its return value of type `R` across the thread
    /// boundary. Affine: consumed by exactly one `join <name>`
    /// (statement or expression form). Distinct from the
    /// payload-free `Task` used by the block-form `task { .. }` /
    /// statement-only `join`, which remains unchanged.
    TaskR(Box<Type>),
    /// `Atomic<T>` — opt-in atomic cell. The four builtin
    /// operations (`atomic_new`, `atomic_load`, `atomic_store`,
    /// `atomic_fetch_add`) all promise sequentially-consistent
    /// ordering across threads. v1 supports `Atomic<i64>` only;
    /// other widths follow the same template. The cell is
    /// affine (different cells have different identities;
    /// copying would silently de-share state), so ops take
    /// `&Atomic<T>`.
    Atomic(Box<Type>),
    /// `Channel<T>` / `Channel<T, N>` — affine handle to an
    /// N-slot bounded ring buffer (Vyukov MPSC). `Channel<T>`
    /// without an explicit capacity defaults to N = 16. N
    /// must be a power of two ≥ 1 (the runtime uses
    /// `t & (N-1)` masking). T ranges over the integer
    /// widths i8..i64 / u8..u64 — checked at construction.
    /// Operations: `channel_new() -> Channel<T, N>` (owned),
    /// `channel_send` (publishes), `channel_recv` (consumes).
    Channel(Box<Type>, u64),
    /// `Mutex<T>` — affine handle to a value protected by a
    /// spin-lock. Direct ops are gated behind a `Guard<T>`
    /// obtained from `mutex_lock(&m) -> Guard<T>`; the guard's
    /// scope-exit drop releases the lock automatically (the
    /// RAII pattern). v1: `Mutex<i64>` only.
    Mutex(Box<Type>),
    /// `Guard<T>` — affine handle returned by `mutex_lock`.
    /// While alive, the holding thread has exclusive access to
    /// the protected `T` via `guard_get(&g)` / `guard_set(&g, v)`.
    /// Dropped at scope exit (the checker emits a `Drop` TypedStmt
    /// which the backends lower to `mutex_unlock`). v1: i64
    /// payload.
    Guard(Box<Type>),
    /// `fn(T1, T2, ...) -> R` — first-class function pointer
    /// over user-defined `fn` declarations. Copyable (a fn
    /// pointer is the same machine word every time you take
    /// it). Indirect calls through a fn-ptr bypass the
    /// name-based call-graph passes (locks_params propagation,
    /// purity checks), so the checker conservatively rejects
    /// indirect calls inside contexts that need those guarantees
    /// (lock holders + pure bodies — see TODO #A3 follow-up).
    FnPtr(Vec<Type>, Box<Type>),
    /// `Closure(T1, T2, …) -> R` — fat-pointer callable
    /// carrying a captured environment alongside a trampoline
    /// fn-pointer. Layout: `{ env: *void, call: fn(*void, T1, T2,
    /// …) -> R }`. Captured anonymous fns materialize as
    /// Closure values; pure fn-pointers coerce to Closure with
    /// a null env and a no-env trampoline that ignores the env
    /// arg. v1 is second-class: the env is stack-allocated at
    /// the let-site, so a Closure cannot outlive the scope in
    /// which it was created. That's sufficient for "pass to
    /// higher-order fn" — the common case — without requiring
    /// heap allocation. Returning Closures or storing them in
    /// long-lived structures awaits a v2 heap-env story.
    /// Arc 5c.
    Closure(Vec<Type>, Box<Type>),
    /// `dyn IfaceName` — fat pointer to a type implementing
    /// the given interface. Layout is `{ &vtable, &data }`;
    /// method calls dispatch through the vtable. Copyable
    /// (two pointer-sized fields). Composition-only — no
    /// inheritance, no parent-class walks. Epic A Phase 1.
    Object(String),
    /// `Box<T>` — owning heap pointer to a sized value of type T.
    /// Affine: each box has exactly one owner and is freed at
    /// scope exit unless moved. Layout is a single pointer
    /// (sizeof(*T)) at the machine level. Constructed via
    /// `box(expr)` which performs the heap allocation and copies
    /// `expr` into the new slot; read via `*b` unary deref;
    /// dropped via `free(b)` at scope exit.
    ///
    /// Supported inner types (both backends): primitives, `dyn
    /// Iface` (a 16-byte fat pointer instead of a plain pointer —
    /// see `Type::is_field_access_indirect`'s doc comment), `Vec
    /// <T>`, `OwnedStr`, and any struct type — including non-Copy
    /// and self-referential ("recursive") ones, e.g. `struct Node
    /// { next: Option<Box<Node>> } ` (BUG-97, 2026-08-04; the
    /// self-referential case's Drop is an iterative, not native-
    /// call-recursive, generated helper — see
    /// `emit_box_recursive_deep_drop_helpers` in backend_c.rs).
    /// Not yet supported: `Box<Box<T>>` and `Box` of a tuple.
    Box(Box<Type>),
    /// `Condvar` — affine handle to a kernel waiter (futex on
    /// Linux, WaitOnAddress on Windows, pthread_cond_t
    /// fallback). Pairs with `Mutex<T>` + `Guard<T>` for
    /// "wait until predicate becomes true" patterns:
    /// `condvar_wait(ref cv, mut ref g)` atomically releases
    /// the mutex, parks, and re-acquires on notify. Notify
    /// ops are by-ref (`notify_one` / `notify_all`). No
    /// payload — condvars are pure signaling primitives.
    Condvar,
    /// `Barrier` — affine rendezvous point: N tasks call
    /// `barrier_wait(mut ref b)` and all block until the Nth
    /// arrives. The "last" thread returns `true`; others return
    /// `false`. One-shot semantics in v1 (single phase only).
    /// Stack-by-value like Mutex/Condvar; no heap allocation.
    Barrier,
    /// `FileHandle` — affine file descriptor: wraps `FILE*` as i64.
    /// Scope-exit Drop calls `fclose` if the value is nonzero.
    /// Returned by `file_open`; consumed by `file_close`.
    FileHandle,
    /// `RwLock<T>` — affine handle to a value protected by a
    /// readers-writer lock. Multiple concurrent readers (via
    /// `ReadGuard<T>`) or one exclusive writer (via
    /// `WriteGuard<T>`). State: 0=unlocked, N>0=N readers,
    /// -1=write-locked. Stack-by-value (like Mutex).
    RwLock(Box<Type>),
    /// `ReadGuard<T>` — affine handle returned by `rwlock_read`.
    /// While alive the holding thread has shared read access to T.
    /// Dropped at scope exit (emits `rwlock_read_unlock`).
    ReadGuard(Box<Type>),
    /// `WriteGuard<T>` — affine handle returned by `rwlock_write`.
    /// While alive the holding thread has exclusive write access.
    /// Dropped at scope exit (emits `rwlock_write_unlock`).
    WriteGuard(Box<Type>),
    /// `Deque<T>` — affine handle to a heap-backed
    /// double-ended ring buffer. push_back / push_front /
    /// pop_back / pop_front are all O(1) amortized; capacity
    /// grows on demand. v1: T = i64 only (mirrors Mutex<i64>
    /// scoping). Drop frees the heap data buffer at scope
    /// exit. Closure #303.
    Deque(Box<Type>),
    /// `HashSet<T>` — affine handle to a heap-backed
    /// open-addressing hash set keyed on T. v1: T = i64 only.
    /// insert / contains are O(1) expected. Drop frees the
    /// keys + occupancy arrays. Closure #304.
    HashSet(Box<Type>),
    /// `HashMap<K, V>` — affine handle to a heap-backed
    /// open-addressing hash map. v1: K = V = i64 only.
    /// insert returns `Option<V>` of the previous value;
    /// get returns `Option<V>` (Copy-V only in v1 — the
    /// AFFINE-TENSION `Option<ref V>` shape is queued for
    /// when V can be non-Copy). Closure #305.
    HashMap(Box<Type>, Box<Type>),
    /// `BTreeSet<T>` — ordered set backed by a sorted Vec
    /// in v1. O(log n) contains, O(n) insert / remove with
    /// memmove shift. Sorted iteration order. v1: T = i64
    /// only. A real B-tree arena variant is queued. Closure
    /// #306.
    BTreeSet(Box<Type>),
    /// `BTreeMap<K, V>` — ordered key/value map backed by
    /// parallel sorted `keys` + `values` Vecs in v1. Same
    /// binary-search lower_bound + memmove shift pattern as
    /// `BTreeSet`. v1: (K, V) = (i64, i64) only. insert /
    /// get / remove return `Option<V>` for Copy-V; the
    /// AFFINE-TENSION `Option<ref V>` shape is queued for
    /// when V goes non-Copy. Closure #307.
    BTreeMap(Box<Type>, Box<Type>),
    /// `UnionFind` — disjoint-set / union-find data structure.
    /// Backing: parent + rank `i64*` arrays. Find uses iterative
    /// path compression; union uses union-by-rank. v1 fixed
    /// element type (i64 indices); a generic element-payload
    /// variant could come later. First Level 4 arena-based
    /// container. Closure #325.
    UnionFind,
    /// `BinaryHeap<T>` — first-class min-heap. Backing: a
    /// single heap-ordered `i64*` buffer + len + capacity.
    /// Sift-up on push, sift-down on pop. pop/peek return
    /// `Option<T>` (no abort on empty). v1: T = i64 only.
    /// Closure #302 ships an in-place heap layered on
    /// `Vec<i64>` via builtins; this wrapper promotes it
    /// to a proper affine container. Level 4 #2. Closure #326.
    BinaryHeap(Box<Type>),
    /// `BloomFilter` — probabilistic membership tester.
    /// Backing: a fixed-size `u8*` bit-array + `num_bits` +
    /// `num_hashes` + `insert_count`. Multi-hash derived from
    /// the existing FNV-1a `hash_i64` + `hash_combine`
    /// builtins. v1 inserts i64 keys (the Hash-interface
    /// extension to user types is queued separately). Level 4
    /// #6. Closure #327.
    BloomFilter,
    /// `Bst<T>` — binary search tree on a node arena.
    /// Backing: parallel `i64*` keys + `i32*` left + `i32*`
    /// right child-index arrays (`-1` = no child). v1 v1
    /// element type is i64 only; AVL / red-black balancing
    /// queued for later closures. Insert / contains / remove
    /// / len / min / max. Level 4 #3. Closure #328.
    Bst(Box<Type>),
    /// `Graph` — weighted directed graph with i64 edge weights
    /// and i32 node indices. Backing: per-edge parallel arrays
    /// `i32* edge_src`, `i32* edge_dst`, `i64* edge_weight`.
    /// Provides BFS / DFS reachability counts and Dijkstra
    /// shortest path on small graphs (O(V^2) inner loop, no
    /// dependency on `BinaryHeap`). Level 4 #5. Closure #329.
    Graph,
    /// `Trie` — prefix tree on a node arena. v1 fixed
    /// alphabet a-z; backing `i32* children` is a flat 26 ×
    /// num_nodes index array (`-1` = no child). `is_end`
    /// is a per-node bool tracking word boundaries.
    /// insert / contains / starts_with / len / node_count.
    /// Level 4 #4. Closure #330.
    Trie,
    /// `SkipList` — probabilistic ordered set on a node arena.
    /// MAX_LEVEL fixed at 8; per-node `forward` indices stored
    /// in a flat `i32*` array of capacity × 8 entries. Geometric
    /// level distribution driven by a stored LCG seed. v1
    /// element type is i64; insert / contains / len / min / max.
    /// Level 4 #7. Closure #331.
    SkipList,
    /// `*const T` — raw immutable pointer. Permitted only inside
    /// an `unsafe(reason = "...")` context (block or function),
    /// per Layer 1.1 of the embedded-vāṇी unsafe plan
    /// (`unsafe.md`). Copy. The pointee is `T`; affine tracking
    /// stops at the pointer boundary (the checker can't know
    /// what's on the other side). Layer 1.2 adds the no-escape
    /// dataflow that prevents a `*const T` derived from a stack
    /// local from being returned, stored in a heap location, or
    /// assigned to a global.
    Ptr(Box<Type>),
    /// `*mut T` — raw mutable pointer. Same gating + no-escape
    /// rules as `Ptr`; the only difference is that `*mut T` can
    /// be cast back to a `mut ref T` for inside-`unsafe`
    /// mutation, while `*const T` cannot.
    PtrMut(Box<Type>),
    /// `Pool<T>` — generational slot pool. Layer 2 of
    /// `unsafe.md`. Owns a heap-backed array of T slots paired
    /// with a per-slot 32-bit generation counter and a free list.
    /// Affine — each `Pool<T>` value is freed at scope exit.
    /// V1: T = i64 only (mirrors HashSet / HashMap / etc.).
    /// The four operations (`pool_new`, `pool_alloc`,
    /// `pool_get`, `pool_free`) ship in a follow-up commit
    /// (Layer 2.1b) alongside the codegen bundles (2.1c).
    Pool(Box<Type>),
    /// `Handle<T>` — `(slot_idx: u32, generation: u32)` opaque
    /// reference into a `Pool<T>`. Layer 2 of `unsafe.md`.
    /// Copy. Dereferencing via `pool_get(p, h)` is bounds-and-
    /// generation-checked at runtime — use-after-free returns
    /// `None` instead of dangling. 8 bytes on every target;
    /// the same machine-word width as a pointer on 64-bit.
    /// V1: T = i64 only.
    Handle(Box<Type>),
    /// `Tainted<T>` — Layer 1.3 of `unsafe.md`. Values
    /// dereferenced through a raw pointer (`*p`) come back
    /// wrapped in `Tainted<T>` to flag them as coming from
    /// outside the safe surface. Storing a tainted value into
    /// a safe-typed slot requires an explicit `assert_safe(t)`
    /// strip — the user vouches that the invariant the safe
    /// surface assumes (e.g. the pointer was valid, the load
    /// wasn't torn) actually holds.
    ///
    /// Tainted carries the underlying T's Copy / affinity
    /// story unchanged: `Tainted<i64>` is Copy because i64 is.
    /// Future revisions could add a runtime check inside
    /// `assert_safe` (e.g. bounds verification when paired
    /// with `BoundedPtr<T>` — Layer 3.2).
    Tainted(Box<Type>),
    /// `BoundedPtr<T>` — Layer 3.2 of `unsafe.md`. Fat pointer
    /// `{ data: *mut T, len: u64, capacity: u64 }` wrapping a
    /// raw pointer with the bounds the allocation knows. The
    /// `bptr_get` / `bptr_set` builtins bounds-check at runtime
    /// (returning `Option<T>` / `bool` on the indexed access).
    /// Copy — it's a view, not an owner. The user holds the
    /// underlying `unsafe_alloc` allocation separately.
    /// V1: T = i64.
    BoundedPtr(Box<Type>),
    /// `Region` — Layer 5 v2 foundation of `unsafe.md`. Affine
    /// bump-allocator arena. Allocations inside the region come
    /// from a single growing buffer; scope-exit drop frees the
    /// whole buffer in one `free` call. Deterministic timing,
    /// O(1) "free" amortized over the entire region, no
    /// per-slot freelist bookkeeping.
    ///
    /// Two pointer flavors are produced by Region allocators:
    /// - `region_alloc_i64(r, v) -> *mut i64` — raw pointer;
    ///   user is responsible for not letting it escape. Used
    ///   for backward compat / inside-`unsafe` arithmetic.
    /// - `region_borrow_i64(r, v) -> ArenaRef<i64>` — the
    ///   lifetime-tagged variant. The no-escape dataflow
    ///   statically rejects ArenaRef returns/heap-stores; zero
    ///   runtime cost per deref.
    Region,
    /// `ArenaRef<T>` — Layer 5 lifetime-tagged pointer.
    /// Semantically a `*mut T` but bound to a `Region`'s scope
    /// by the no-escape dataflow (Layer 1.2 extended to also
    /// cover ArenaRef). Reading / writing through it is direct
    /// (no Tainted wrapping, no canary check, no generation
    /// check) — the compile-time scope binding IS the safety
    /// proof.
    ///
    /// V1: T = i64. Copy at the value level (it's a view, not
    /// an owner — the Region owns the underlying storage).
    /// The full unsafe.md design names this `&'arena T`; the
    /// `ArenaRef<T>` spelling avoids introducing lifetime-
    /// parameter syntax into the type system while delivering
    /// the same safety guarantee.
    ArenaRef(Box<Type>),
}

impl Type {
    pub fn is_integer(&self) -> bool {
        matches!(
            self,
            Type::I8
                | Type::I16
                | Type::I32
                | Type::I64
                | Type::U8
                | Type::U16
                | Type::U32
                | Type::U64
        )
    }

    pub fn is_signed_integer(&self) -> bool {
        matches!(self, Type::I8 | Type::I16 | Type::I32 | Type::I64)
    }

    pub fn is_unsigned_integer(&self) -> bool {
        matches!(self, Type::U8 | Type::U16 | Type::U32 | Type::U64)
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Type::F32 | Type::F64)
    }

    pub fn is_numeric(&self) -> bool {
        self.is_integer() || self.is_float()
    }

    pub fn is_array(&self) -> bool {
        matches!(self, Type::Array { .. })
    }

    pub fn is_vec(&self) -> bool {
        matches!(self, Type::Vec(_))
    }

    pub fn is_ref(&self) -> bool {
        matches!(self, Type::Ref(_))
    }

    pub fn is_ref_mut(&self) -> bool {
        matches!(self, Type::RefMut(_))
    }

    pub fn is_any_ref(&self) -> bool {
        self.is_ref() || self.is_ref_mut()
    }

    /// Strip outer Ref(_) / RefMut(_) wrappers and return the referent.
    pub fn deref(&self) -> &Type {
        match self {
            Type::Ref(inner) | Type::RefMut(inner) => inner.deref(),
            other => other,
        }
    }

    /// True for Ref/RefMut, and for `Box<T>` where `T` is not
    /// `dyn Iface`. Both backends lower `Box<T>` (T != dyn Iface) to
    /// a bare `T*` — bit-identical to Ref/RefMut's own runtime
    /// representation — so field access can treat them the same way
    /// ("one level of indirection to peel"). `Box<dyn Iface>` is
    /// excluded: it lowers to the 16-byte fat-pointer struct itself,
    /// not a pointer to a field-bearing aggregate.
    /// Deliberately a NEW, narrowly-scoped query rather than folded
    /// into `is_any_ref()`/`deref()` above: those are consulted by
    /// 60+ call sites (borrow-checking, moves, drop) that assume
    /// Ref/RefMut's specific *borrowed* semantics, which an owned
    /// Box must not be conflated with.
    pub fn is_field_access_indirect(&self) -> bool {
        match self {
            Type::Ref(_) | Type::RefMut(_) => true,
            Type::Box(inner) => !matches!(**inner, Type::Object(_)),
            _ => false,
        }
    }

    /// Like `deref()`, but also peels a `Box<T>` layer (except
    /// `Box<dyn Iface>` — see `is_field_access_indirect`). Used
    /// exclusively for field-access resolution; see that method's
    /// doc comment for why this is kept separate from `deref()`.
    pub fn deref_through_box(&self) -> &Type {
        match self {
            Type::Ref(inner) | Type::RefMut(inner) => inner.deref_through_box(),
            Type::Box(inner) if !matches!(**inner, Type::Object(_)) => inner.deref_through_box(),
            other => other,
        }
    }

    pub fn is_copy(&self) -> bool {
        // References are Copy (cheap pointer copy). Owned aggregates
        // and OwnedStr (heap-allocated, must be freed exactly once)
        // are not Copy. `Task` is affine: each handle is consumed
        // by exactly one `join`, so it's not Copy either. `Atomic<T>`
        // owns a unique cell identity — copying would silently
        // de-share state across threads, so it's affine too.
        match self {
            // Gap #4 (DHRUVAOS_ERGONOMICS_TODO.md): a `[T; N]` of
            // Copy elements is itself Copy -- both backends already
            // emit a real whole-array copy (LLVM: load/store the
            // aggregate; C: memcpy) for `let ys: [T; N] = xs;`
            // regardless of this flag (see backend_llvm.rs's own
            // `TypedExprKind::Var(src)` arm in the Array `Let` case,
            // and backend_c.rs's matching memcpy-from-array form) --
            // this was purely a checker-level move-tracking
            // restriction with no codegen dependency on it, unlike
            // `Vec<T>`'s own genuinely heap-backed, always-affine
            // storage right below. An array of a non-Copy element
            // (e.g. `[OwnedStr; N]`, `[Struct-with-OwnedStr; N]`)
            // stays affine via the same recursive `element.is_copy()`
            // rule `Type::Tuple` already uses below.
            Type::Array { element, .. } => element.is_copy(),
            Type::Vec(_)
            | Type::OwnedStr
            | Type::Task
            | Type::TaskR(_)
            | Type::Atomic(_)
            | Type::Channel(_, _)
            | Type::Mutex(_)
            | Type::Guard(_)
            | Type::Condvar
            | Type::Barrier
            | Type::FileHandle
            | Type::RwLock(_)
            | Type::ReadGuard(_)
            | Type::WriteGuard(_)
            | Type::Deque(_)
            | Type::HashSet(_)
            | Type::HashMap(_, _)
            | Type::BTreeSet(_)
            | Type::BTreeMap(_, _)
            | Type::UnionFind
            | Type::BinaryHeap(_)
            | Type::BloomFilter
            | Type::Bst(_)
            | Type::Graph
            | Type::Trie
            | Type::SkipList
            // `Pool<T>` is affine — it owns a heap-backed slot
            // array, generation counters, and a free list. Each
            // pool's scope-exit drop frees those arrays. Layer 2
            // of `unsafe.md`.
            | Type::Pool(_)
            // `Region` is affine — owns the bump-allocated buffer
            // (Layer 5 v2 foundation of `unsafe.md`).
            | Type::Region
            // `Box<T>` is affine — owns a heap allocation that
            // must be freed at scope exit. Copying would alias
            // the heap pointer and double-free. L2 Phase 1.
            | Type::Box(_) => false,
            // `Handle<T>` is Copy — two u32 fields, 8 bytes
            // total, no ownership story. The Pool owns the
            // storage; the Handle is just an opaque key.
            Type::Handle(_) => true,
            // `Tainted<T>` inherits the inner T's Copy story.
            // V1: only `Tainted<i64>` is actually produced
            // (raw-pointer deref through `*const i64` / `*mut
            // i64`), and i64 is Copy — so this is `true` in
            // practice. The recursive call keeps the rule
            // honest when the inner T is something non-Copy
            // (a future commit could allow that).
            Type::Tainted(inner) => inner.is_copy(),
            // `BoundedPtr<T>` is a view (Copy). Holds a raw
            // pointer plus bounds; the underlying allocation is
            // owned separately. Same Copy story as Ref / RefMut.
            Type::BoundedPtr(_) => true,
            // `ArenaRef<T>` is a view (Copy). The Region owns
            // the storage; the ArenaRef is a thin lifetime-
            // tagged pointer.
            Type::ArenaRef(_) => true,
            // Raw pointers are Copy — they're machine words.
            // The pointee's affinity is not tracked through the
            // raw boundary (that's the whole point of `unsafe`).
            // Layer 1.2's no-escape dataflow restricts where
            // they can travel, not whether they Copy.
            Type::Ptr(_) | Type::PtrMut(_) => true,
            Type::Ref(_) | Type::RefMut(_) => true,
            // Structs with at least one affine field (OwnedStr in v1)
            // are themselves affine — copying would alias the heap
            // buffer and double-free at scope exit. T1.2 phase 2b.
            Type::Struct(name) => !struct_has_non_copy_field(name),
            // Enums with at least one heap-shaped payload
            // (OwnedStr in v1) are also affine; the Drop
            // emission switches on the tag to free.
            Type::Enum(name) => !enum_has_non_copy_payload(name),
            // Tuples are Copy only when ALL elements are Copy.
            // A (OwnedStr, i64) tuple owns a heap buffer and
            // must be dropped exactly once at scope exit.
            Type::Tuple(elements) => elements.iter().all(|e| e.is_copy()),
            _ => true,
        }
    }

    pub fn bits(&self) -> Option<u16> {
        match self {
            Type::I8 | Type::U8 => Some(8),
            Type::I16 | Type::U16 => Some(16),
            Type::I32 | Type::U32 => Some(32),
            Type::I64 | Type::U64 => Some(64),
            Type::Slice(_) | Type::Vec128(_) | Type::Vec256(_) | Type::Vec512(_) | Type::F32 | Type::F64 | Type::Bool | Type::Str | Type::OwnedStr | Type::Array { .. } | Type::Vec(_) | Type::Ref(_) | Type::RefMut(_) | Type::Task | Type::TaskR(_) | Type::Atomic(_) | Type::Channel(_, _) | Type::Mutex(_) | Type::Guard(_) | Type::Condvar | Type::Barrier | Type::FileHandle | Type::RwLock(_) | Type::ReadGuard(_) | Type::WriteGuard(_) | Type::Deque(_) | Type::HashSet(_) | Type::HashMap(_, _) | Type::BTreeSet(_) | Type::BTreeMap(_, _) | Type::UnionFind | Type::BinaryHeap(_) | Type::BloomFilter | Type::Bst(_) | Type::Graph | Type::Trie | Type::SkipList | Type::FnPtr(_, _) | Type::Closure(_, _) | Type::Tuple(_) | Type::Struct(_) | Type::Enum(_) | Type::Apply { .. } | Type::Param(_) | Type::Object(_) | Type::Ptr(_) | Type::PtrMut(_) | Type::Pool(_) | Type::Handle(_) | Type::Tainted(_) | Type::BoundedPtr(_) | Type::Region | Type::ArenaRef(_) | Type::Box(_) => None,
        }
    }

    pub fn min_value(&self) -> Option<i128> {
        match self {
            Type::I8 => Some(i8::MIN as i128),
            Type::I16 => Some(i16::MIN as i128),
            Type::I32 => Some(i32::MIN as i128),
            Type::I64 => Some(i64::MIN as i128),
            Type::U8 | Type::U16 | Type::U32 | Type::U64 => Some(0),
            Type::Slice(_) | Type::Vec128(_) | Type::Vec256(_) | Type::Vec512(_) | Type::F32 | Type::F64 | Type::Bool | Type::Str | Type::OwnedStr | Type::Array { .. } | Type::Vec(_) | Type::Ref(_) | Type::RefMut(_) | Type::Task | Type::TaskR(_) | Type::Atomic(_) | Type::Channel(_, _) | Type::Mutex(_) | Type::Guard(_) | Type::Condvar | Type::Barrier | Type::FileHandle | Type::RwLock(_) | Type::ReadGuard(_) | Type::WriteGuard(_) | Type::Deque(_) | Type::HashSet(_) | Type::HashMap(_, _) | Type::BTreeSet(_) | Type::BTreeMap(_, _) | Type::UnionFind | Type::BinaryHeap(_) | Type::BloomFilter | Type::Bst(_) | Type::Graph | Type::Trie | Type::SkipList | Type::FnPtr(_, _) | Type::Closure(_, _) | Type::Tuple(_) | Type::Struct(_) | Type::Enum(_) | Type::Apply { .. } | Type::Param(_) | Type::Object(_) | Type::Ptr(_) | Type::PtrMut(_) | Type::Pool(_) | Type::Handle(_) | Type::Tainted(_) | Type::BoundedPtr(_) | Type::Region | Type::ArenaRef(_) | Type::Box(_) => None,
        }
    }

    pub fn max_value(&self) -> Option<i128> {
        match self {
            Type::I8 => Some(i8::MAX as i128),
            Type::I16 => Some(i16::MAX as i128),
            Type::I32 => Some(i32::MAX as i128),
            Type::I64 => Some(i64::MAX as i128),
            Type::U8 => Some(u8::MAX as i128),
            Type::U16 => Some(u16::MAX as i128),
            Type::U32 => Some(u32::MAX as i128),
            Type::U64 => Some(u64::MAX as i128),
            Type::Slice(_) | Type::Vec128(_) | Type::Vec256(_) | Type::Vec512(_) | Type::F32 | Type::F64 | Type::Bool | Type::Str | Type::OwnedStr | Type::Array { .. } | Type::Vec(_) | Type::Ref(_) | Type::RefMut(_) | Type::Task | Type::TaskR(_) | Type::Atomic(_) | Type::Channel(_, _) | Type::Mutex(_) | Type::Guard(_) | Type::Condvar | Type::Barrier | Type::FileHandle | Type::RwLock(_) | Type::ReadGuard(_) | Type::WriteGuard(_) | Type::Deque(_) | Type::HashSet(_) | Type::HashMap(_, _) | Type::BTreeSet(_) | Type::BTreeMap(_, _) | Type::UnionFind | Type::BinaryHeap(_) | Type::BloomFilter | Type::Bst(_) | Type::Graph | Type::Trie | Type::SkipList | Type::FnPtr(_, _) | Type::Closure(_, _) | Type::Tuple(_) | Type::Struct(_) | Type::Enum(_) | Type::Apply { .. } | Type::Param(_) | Type::Object(_) | Type::Ptr(_) | Type::PtrMut(_) | Type::Pool(_) | Type::Handle(_) | Type::Tainted(_) | Type::BoundedPtr(_) | Type::Region | Type::ArenaRef(_) | Type::Box(_) => None,
        }
    }

    pub fn float_rank(&self) -> Option<u8> {
        match self {
            Type::F32 => Some(32),
            Type::F64 => Some(64),
            _ => None,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::I8 => write!(formatter, "i8"),
            Type::I16 => write!(formatter, "i16"),
            Type::I32 => write!(formatter, "i32"),
            Type::I64 => write!(formatter, "i64"),
            Type::U8 => write!(formatter, "u8"),
            Type::U16 => write!(formatter, "u16"),
            Type::U32 => write!(formatter, "u32"),
            Type::U64 => write!(formatter, "u64"),
            Type::F32 => write!(formatter, "f32"),
            Type::F64 => write!(formatter, "f64"),
            Type::Bool => write!(formatter, "bool"),
            Type::Str => write!(formatter, "Str"),
            Type::OwnedStr => write!(formatter, "OwnedStr"),
            Type::Array { element, length } => write!(formatter, "[{}; {}]", element, length),
            Type::Vec(element) => write!(formatter, "Vec<{}>", element),
            Type::Slice(element) => write!(formatter, "[{}]", element),
            Type::Vec128(element) => write!(formatter, "vec128<{}>", element),
            Type::Vec256(element) => write!(formatter, "vec256<{}>", element),
            Type::Vec512(element) => write!(formatter, "vec512<{}>", element),
            Type::Ref(inner) => write!(formatter, "ref {}", inner),
            Type::RefMut(inner) => write!(formatter, "mut ref {}", inner),
            Type::Task => write!(formatter, "Task"),
            Type::TaskR(inner) => write!(formatter, "Task<{}>", inner),
            Type::Atomic(inner) => write!(formatter, "Atomic<{}>", inner),
            Type::Channel(inner, capacity) => {
                if *capacity == 16 {
                    write!(formatter, "Channel<{}>", inner)
                } else {
                    write!(formatter, "Channel<{}, {}>", inner, capacity)
                }
            }
            Type::Mutex(inner) => write!(formatter, "Mutex<{}>", inner),
            Type::Guard(inner) => write!(formatter, "Guard<{}>", inner),
            Type::Condvar => write!(formatter, "Condvar"),
            Type::Barrier => write!(formatter, "Barrier"),
            Type::FileHandle => write!(formatter, "FileHandle"),
            Type::RwLock(inner) => write!(formatter, "RwLock<{}>", inner),
            Type::ReadGuard(inner) => write!(formatter, "ReadGuard<{}>", inner),
            Type::WriteGuard(inner) => write!(formatter, "WriteGuard<{}>", inner),
            Type::Deque(inner) => write!(formatter, "Deque<{}>", inner),
            Type::Box(inner) => write!(formatter, "Box<{}>", inner),
            Type::HashSet(inner) => write!(formatter, "HashSet<{}>", inner),
            Type::HashMap(k, v) => write!(formatter, "HashMap<{}, {}>", k, v),
            Type::BTreeSet(inner) => write!(formatter, "BTreeSet<{}>", inner),
            Type::BTreeMap(k, v) => write!(formatter, "BTreeMap<{}, {}>", k, v),
            Type::UnionFind => write!(formatter, "UnionFind"),
            Type::BinaryHeap(inner) => write!(formatter, "BinaryHeap<{}>", inner),
            Type::BloomFilter => write!(formatter, "BloomFilter"),
            Type::Bst(inner) => write!(formatter, "Bst<{}>", inner),
            Type::Graph => write!(formatter, "Graph"),
            Type::Trie => write!(formatter, "Trie"),
            Type::SkipList => write!(formatter, "SkipList"),
            Type::FnPtr(params, ret) => {
                write!(formatter, "fn(")?;
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        write!(formatter, ", ")?;
                    }
                    write!(formatter, "{}", p)?;
                }
                write!(formatter, ") -> {}", ret)
            }
            Type::Closure(params, ret) => {
                write!(formatter, "Closure(")?;
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        write!(formatter, ", ")?;
                    }
                    write!(formatter, "{}", p)?;
                }
                write!(formatter, ") -> {}", ret)
            }
            Type::Tuple(elements) => {
                write!(formatter, "(")?;
                for (i, e) in elements.iter().enumerate() {
                    if i > 0 {
                        write!(formatter, ", ")?;
                    }
                    write!(formatter, "{}", e)?;
                }
                write!(formatter, ")")
            }
            Type::Struct(name) => write!(formatter, "{}", name),
            Type::Enum(name) => write!(formatter, "{}", name),
            Type::Apply { name, args } => {
                write!(formatter, "{}<", name)?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        write!(formatter, ", ")?;
                    }
                    write!(formatter, "{}", a)?;
                }
                write!(formatter, ">")
            }
            Type::Param(name) => write!(formatter, "{}", name),
            Type::Object(iface) => write!(formatter, "dyn {}", iface),
            Type::Ptr(inner) => write!(formatter, "*const {}", inner),
            Type::PtrMut(inner) => write!(formatter, "*mut {}", inner),
            Type::Pool(inner) => write!(formatter, "Pool<{}>", inner),
            Type::Handle(inner) => write!(formatter, "Handle<{}>", inner),
            Type::Tainted(inner) => write!(formatter, "Tainted<{}>", inner),
            Type::BoundedPtr(inner) => write!(formatter, "BoundedPtr<{}>", inner),
            Type::Region => write!(formatter, "Region"),
            Type::ArenaRef(inner) => write!(formatter, "ArenaRef<{}>", inner),
        }
    }
}

/// #27: an inline format spec attached to a `print` item --
/// `print x:03;` (zero_pad=true, width=Some(3)), `print y:.2;`
/// (precision=Some(2)), `print z:08.3;` (both). Lexed as a single
/// atomic `TokenKind::FormatSpec` token (see its doc comment in
/// `lexer.rs` for why) and carried through unchanged from parser to
/// codegen -- width/precision are compile-time literal digits only,
/// never runtime-substituted, so every backend can bake a literal
/// printf format string at the call site.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormatSpec {
    pub zero_pad: bool,
    pub width: Option<u32>,
    pub precision: Option<u32>,
    pub span: Span,
}

/// One item in a `print` statement's comma-separated list.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintItem {
    Expr(Expr, Option<FormatSpec>),
    Str(String, Option<FormatSpec>),
}

/// Operators allowed in a reduction clause. A superset of the
/// `BinaryOp` infix operators plus the function-style `min`/`max`
/// that aren't first-class operators in source code (no infix
/// syntax). Kept separate from `BinaryOp` so adding reduction
/// operators doesn't ripple through every numeric-binary match
/// arm in the language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReductionOp {
    Add,
    Mul,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Min,
    Max,
}

impl ReductionOp {
    /// Source-level spelling used in `reduce <var> with <op>;`.
    /// Used by the formatter and by per-backend pragmas / atomics.
    pub fn display_symbol(self) -> &'static str {
        match self {
            ReductionOp::Add => "+",
            ReductionOp::Mul => "*",
            ReductionOp::And => "&&",
            ReductionOp::Or => "||",
            ReductionOp::BitAnd => "&",
            ReductionOp::BitOr => "|",
            ReductionOp::BitXor => "^",
            ReductionOp::Min => "min",
            ReductionOp::Max => "max",
        }
    }
}

/// A `reduce <var> with <op>;` clause attached to a `parallel
/// for`. The named outer binding must be updated only via the
/// declared op inside the body (verified by the effects checker);
/// each thread maintains a partial value and the runtime combines
/// them across threads at the end of the loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Reduction {
    pub var: String,
    pub op: ReductionOp,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Let {
        name: String,
        annotation: Option<Type>,
        expr: Expr,
        span: Span,
    },
    /// Destructuring `let (a, b, …) = expr;`. Sugar — the
    /// checker desugars into a sequence of `TypedStmt::Let`s:
    /// a temp binding holding the RHS plus one per-name `Let`
    /// reading `temp.<i>` via `TypedExprKind::TupleAccess`.
    /// TypedStmt has no matching variant. T1.1.
    LetTuple {
        names: Vec<String>,
        annotation: Option<Type>,
        expr: Expr,
        span: Span,
    },
    Return {
        expr: Expr,
        span: Span,
    },
    Assert {
        expr: Expr,
        /// Optional human-readable message emitted on runtime failure
        /// (e.g. `assert i < n, "index out of range";`).
        message: Option<String>,
        span: Span,
    },
    Prove {
        expr: Expr,
        span: Span,
    },
    /// `print item1, item2, …;` — each item is either an
    /// expression or a string literal. Items are printed in order,
    /// space-separated, terminated by a newline. The string-literal
    /// form supports basic labels (`print "x =", x;`) without yet
    /// introducing a full Str type into the type system.
    Print {
        items: Vec<PrintItem>,
        span: Span,
    },
    /// `eprint` — same as `Print` but writes to stderr.
    EPrint {
        items: Vec<PrintItem>,
        span: Span,
    },
    /// `print { items1; items2; items3; }` — each semicolon-terminated
    /// group is a separate output line. Desugars to multiple `Print`
    /// statements in the checker.
    PrintBlock {
        groups: Vec<Vec<PrintItem>>,
        span: Span,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        span: Span,
    },
    While {
        label: Option<String>,
        cond: Expr,
        invariants: Vec<Expr>,
        body: Vec<Stmt>,
        span: Span,
    },
    Assign {
        name: String,
        expr: Expr,
        span: Span,
    },
    Break {
        label: Option<String>,
        value: Option<Box<Expr>>,
        span: Span,
    },
    Continue {
        label: Option<String>,
        span: Span,
    },
    IndexAssign {
        name: String,
        index: Expr,
        /// `xs[i].field = …;` — single-level field path on the
        /// indexed element. Empty for plain `xs[i] = v;`. v1
        /// supports single-level paths (struct field) and
        /// requires the Vec/array element to be a Copy struct.
        /// T1.2 phase 2b follow-up.
        field_path: Vec<String>,
        value: Expr,
        span: Span,
    },
    /// `place.field = value;` — assign through a place
    /// expression to one of its declared struct fields.
    /// The place is restricted in v1: it must be a simple
    /// `Var` (`p.x = …;`) or a borrow of one
    /// (`self.x = …;` when `self: mut ref Point`). The
    /// checker enforces the borrow's mutability and the
    /// field's existence/type. T1.2 phase 2a follow-up.
    FieldAssign {
        object: Expr,
        field: String,
        field_span: Span,
        value: Expr,
        span: Span,
    },
    For {
        label: Option<String>,
        var: String,
        start: Expr,
        end: Expr,
        invariants: Vec<Expr>,
        body: Vec<Stmt>,
        span: Span,
        /// Set by the parser when the loop was written `parallel
        /// for i in start..end { ... }`. The checker requires the
        /// body to be side-effect-free (same rules as `pure fn`),
        /// which makes every iteration provably independent.
        /// Backends today still lower this to a sequential loop;
        /// the verifier is the value-add until a backend follow-up
        /// adds actual threading.
        parallel: bool,
        /// `reduce <var> with <op>;` clauses (one or more) carved
        /// out of the strict pure-body rule: the body may update
        /// each declared variable via the named associative op
        /// (`+` today; other ops are easy follow-ons). The runtime
        /// gives each thread a private partial value and combines
        /// them after the loop. Only valid when `parallel` is true.
        reductions: Vec<Reduction>,
        /// `true` when written `for VAR from HIGH downto LOW { .. }`
        /// (descending, step 1) instead of `for VAR from LOW to HIGH
        /// { .. }` (ascending, step 1, the `false`/default case).
        /// Both forms are half-open: `to` excludes `end`; `downto`
        /// excludes `end` too (walks `start, start-1, ..., end+1`).
        descending: bool,
        /// `step EXPR` clause -- the stride between successive loop
        /// variable values (`for i from 0 to 20 step 3` walks `0, 3,
        /// 6, ..., 18`). `None` means the default stride of 1 (the
        /// pre-existing behavior). Only valid on sequential loops --
        /// rejected at parse time on `parallel for` (see L29 in
        /// docs/v1_limitations.md).
        step: Option<Expr>,
    },
    /// `for x in &xs { body }` (borrow) or `for x in xs { body }` (consume).
    /// In both cases `x` is the (Copy) element type. `consumes = true`
    /// transfers ownership of `xs` into the loop; for `Vec<T>` the buffer
    /// is freed at the end of the loop.
    ForIter {
        label: Option<String>,
        var: String,
        collection: String,
        consumes: bool,
        body: Vec<Stmt>,
        span: Span,
    },
    /// `task <name> { <body> }` — declares an affine `Task` handle
    /// and a side-effect-free body. The checker enforces the same
    /// purity rules as a `parallel for` body (no print, no
    /// IndexAssign, no impure calls; reductions don't apply). v1
    /// lowers the body inline at the spawn site; a real threading
    /// follow-up uses the verifier's race-freedom proof
    /// unchanged.
    TaskSpawn {
        name: String,
        body: Vec<Stmt>,
        span: Span,
    },
    /// `join <name>;` — consumes the `Task` handle named by
    /// `<name>`. The checker requires `<name>` to be in scope as
    /// `Task` and not yet joined.
    TaskJoin {
        name: String,
        span: Span,
    },
    /// `detach <name>;` — consumes the `Task` handle named by
    /// `<name>` WITHOUT waiting for it or retrieving its result:
    /// the spawned thread keeps running independently, and the
    /// process can still exit (or the enclosing function return)
    /// without blocking on it. The checker accepts this as an
    /// alternative to `join <name>;` for satisfying the "every
    /// spawned task must be consumed exactly once" affine rule —
    /// `detach`/`join` are mutually exclusive per task, and each
    /// still applies at most once.
    Detach {
        name: String,
        span: Span,
    },
    /// `cancel <name>;` — signals a still-running `Task` (spawned,
    /// not yet joined or detached) to stop. Sets a shared
    /// cancellation flag the spawned thread's cancel-aware blocking
    /// builtins (`tcp_accept`, `tcp_recv`) check on `EINTR`, and
    /// sends a wakeup signal (POSIX `pthread_kill`, a reserved
    /// signal with a no-op handler installed at runtime start) so a
    /// syscall already blocked right now is interrupted promptly
    /// rather than only being noticed on its NEXT call. Unlike
    /// `join`/`detach`, `cancel` does NOT consume the `Task` handle
    /// -- the checker still requires exactly one of `join`/`detach`
    /// afterward; `cancel` just makes that eventual `join` return
    /// sooner. Calling `cancel` more than once on the same task is
    /// harmless (idempotent — the flag is simply set again). Windows
    /// has no `pthread_kill` equivalent wired up yet: the flag is
    /// still set (a CPU-bound thread that polls it cooperatively
    /// still stops), but a thread blocked inside a real blocking
    /// syscall is not forcibly interrupted there. English-only
    /// keyword for now, matching `detach`'s own initial scope.
    Cancel {
        name: String,
        span: Span,
    },
    /// `unsafe(reason = "...") { <body> }` — lexically scoped
    /// block where raw-pointer / FFI primitives that the affine +
    /// Z3 surface can't verify are permitted. `reason` is
    /// mandatory at parse time (non-empty, ≤256 chars,
    /// ASCII-printable, no embedded newlines). The reason is
    /// emitted as machine-readable debug metadata in both
    /// backends so certification tooling (ASIL-D / DO-178C /
    /// IEC 62304) can extract deviation records from the
    /// compiled artifact. Embedded-target only — hosted builds
    /// reject this construct at parse time. Layer 1.1 of
    /// `unsafe.md`.
    UnsafeBlock {
        reason: String,
        reason_span: Span,
        body: Vec<Stmt>,
        span: Span,
    },
    /// `if let Pattern = scrutinee { then_body } [else { else_body }]`
    /// Sugar for a single-arm match in statement position. M1.
    IfLet {
        pattern: Pattern,
        pattern_span: Span,
        scrutinee: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        span: Span,
    },
    /// `while let Pattern = scrutinee { body }` — loop-while-match. M1.
    WhileLet {
        label: Option<String>,
        pattern: Pattern,
        pattern_span: Span,
        scrutinee: Expr,
        invariants: Vec<Expr>,
        body: Vec<Stmt>,
        span: Span,
    },
    /// L3: `select { await <poll_call> => <binding> { <body> } … }` —
    /// round-robin poll loop over multiple async operations; runs the
    /// first arm whose poll function returns a non-(-2) value.
    Select {
        arms: Vec<SelectArm>,
        span: Span,
    },
}

/// One arm of a `select` statement. `poll_call` is the expression
/// that drives the poll (typically a `__poll_<name>(mut ref task)`
/// call); `binding` names the result variable ("_" to discard);
/// `body` executes when that arm is ready.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectArm {
    pub poll_call: Expr,
    pub binding: String,
    pub body: Vec<Stmt>,
    pub span: Span,
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. }
            | Stmt::LetTuple { span, .. }
            | Stmt::Return { span, .. }
            | Stmt::Assert { span, .. }
            | Stmt::Prove { span, .. }
            | Stmt::Print { span, .. }
            | Stmt::EPrint { span, .. }
            | Stmt::PrintBlock { span, .. }
            | Stmt::If { span, .. }
            | Stmt::While { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::Break { span, .. }
            | Stmt::Continue { span, .. }
            | Stmt::IndexAssign { span, .. }
            | Stmt::FieldAssign { span, .. }
            | Stmt::For { span, .. }
            | Stmt::ForIter { span, .. }
            | Stmt::TaskSpawn { span, .. }
            | Stmt::TaskJoin { span, .. }
            | Stmt::Detach { span, .. }
            | Stmt::Cancel { span, .. }
            | Stmt::UnsafeBlock { span, .. }
            | Stmt::IfLet { span, .. }
            | Stmt::WhileLet { span, .. }
            | Stmt::Select { span, .. } => *span,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Int(i128),
    Float(f64),
    Bool(bool),
    /// `"literal"` as an expression with `Type::Str`. Currently only
    /// usable in argument position (calls to functions taking
    /// `Str`) and as a print item; let-bound `Str` is deferred.
    Str(String),
    Var(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        name: String,
        /// Source-byte span of the callee identifier only
        /// (not the `( … )` argument list). LSP semantic
        /// tokens override the lexer's default `variable`
        /// tint with `function` at this span.
        name_span: Span,
        args: Vec<Expr>,
    },
    /// `callee_expr(args)` where the callee is not a bare identifier —
    /// e.g. `fs[0](10)` or `get_fn()(42)`. The checker type-checks
    /// the callee expression, verifies its type is `fn(T…)->R` or
    /// `Closure(T…,R)`, and lowers to `TypedExprKind::CallIndirect`.
    IndirectCall {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    /// `receiver.method(args)` — desugared by the checker
    /// to a regular `Call` whose name is the mangled
    /// `<TypeName>_<methodName>` and whose first argument
    /// is `receiver`. T1.2 phase 2a.
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        method_span: Span,
        args: Vec<Expr>,
    },
    Cast {
        expr: Box<Expr>,
        ty: Type,
    },
    ArrayLit {
        elements: Vec<Expr>,
    },
    Index {
        array: Box<Expr>,
        index: Box<Expr>,
    },
    Len {
        array: Box<Expr>,
    },
    Ref {
        inner: Box<Expr>,
    },
    RefMut {
        inner: Box<Expr>,
    },
    /// Tuple constructor `(e1, e2, …, en)`. n in 2..=4 (v1).
    /// Lowers to a per-shape `intent_tuple_<tags>` struct
    /// build in both backends. T1.1.
    Tuple(Vec<Expr>),
    /// Tuple field read `t.0` / `t.1` / …. Synthesized by
    /// the parser when it desugars destructure-let
    /// `let (a, b) = expr;` into a temp + per-name reads.
    /// Not emitted directly by user source in v1. T1.1.
    TupleAccess {
        tuple: Box<Expr>,
        index: u32,
    },
    /// Struct literal `Name { f1: e1, f2: e2 }`. Type checker
    /// verifies all required fields are present and types
    /// match. T1.2.
    StructLit {
        type_name: String,
        type_name_span: Span,
        fields: Vec<(String, Expr)>,
    },
    /// Field read `obj.field`. Distinct from `TupleAccess`
    /// (which uses a numeric index) — `FieldAccess` carries
    /// a field name, looked up against the struct's
    /// declaration. T1.2.
    FieldAccess {
        object: Box<Expr>,
        field: String,
    },
    /// `match scrutinee { Color.Red then expr, … }` expression.
    /// Arms are exhaustive (every variant of the scrutinee's
    /// enum type must be matched). All arm RHSs must have
    /// the same type, which becomes the match expression's
    /// type. T1.3.
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    /// `if cond { expr } else { expr }` as an expression.
    /// Both branches must be a single expression in braces;
    /// statement-bearing branches stay as `Stmt::If`. The
    /// branch types must unify. T4 (if-as-expression).
    IfExpr {
        cond: Box<Expr>,
        then_value: Box<Expr>,
        else_value: Box<Expr>,
    },
    /// `{ stmt; stmt; tail-expr }` — block expression.
    /// Statements execute in order in a fresh nested scope;
    /// the tail expression's value becomes the block's value
    /// and type. Inner-scope `let` shadows don't leak (same
    /// rules as `if`/`while`/`for` bodies). Enables
    /// non-trivial `let` initializers (`let r = { let a = …;
    /// let b = …; a + b };`) and richer match-arm bodies.
    Block {
        stmts: Vec<Stmt>,
        tail: Box<Expr>,
    },
    /// `try EXPR` — error-propagation sugar. EXPR must
    /// evaluate to a payloaded enum where exactly one
    /// variant carries a payload and exactly one is
    /// payload-less. If EXPR is the payloaded variant, the
    /// inner value becomes the expression's result.
    /// Otherwise the enclosing function early-returns the
    /// payload-less variant. Requires the enclosing fn's
    /// return type to match EXPR's enum type. T2.6.
    Try {
        inner: Box<Expr>,
    },
    /// `while cond { body }` in expression position, yielding
    /// the value passed to `break value;`. The checker lowers
    /// `let x: T = while ... { break val; }` to a temp-var
    /// sequence so backends never see this variant directly.
    WhileLoop {
        label: Option<String>,
        cond: Box<Expr>,
        body: Vec<Stmt>,
    },
    /// Universal quantifier — `forall var: ty, body`.
    /// `body` must be Bool-typed. Only meaningful in proof
    /// positions (`invariant`, `requires`, `ensures`, `prove`).
    /// The checker type-checks the body with `var` in scope;
    /// the SMT encoder emits `(forall ((var Sort)) body)`.
    Forall {
        var: String,
        ty: Type,
        body: Box<Expr>,
    },
    /// Anonymous fn expression — `fn(p: T) -> R { body }`
    /// in value position. v1 has no captured environment:
    /// the body sees only the listed params + top-level
    /// names. The checker pre-pass `lambda_lift_program`
    /// lifts each AnonFn into a generated top-level
    /// function `__anon_fn_<N>` and replaces this
    /// expression with `Var(name)`, so downstream type-
    /// checking treats it as a bare fn-pointer reference.
    /// Captures (closures with environment) are queued
    /// for the next closure. Closure #308.
    AnonFn {
        params: Vec<Param>,
        return_type: Type,
        body: Vec<Stmt>,
        /// Span of the `fn` keyword for error messages.
        fn_span: Span,
        /// ARC 3a: explicit by-ref capture list. Names listed
        /// here are captured as `Ref<T>` rather than by-value.
        /// Surface syntax: `fn(p: T) -> R [ref name1, ref name2]
        /// { body }`. Empty list means all captures are implicit
        /// and by-value (the v1 default, preserved for backwards
        /// compatibility). The lambda-lift pass uses this list
        /// to decide which captured names get `Type::Ref(...)`
        /// hoisted-param types and which call-sites pass
        /// `ref name` instead of bare `name`.
        ref_captures: Vec<String>,
    },
    /// `task <fn_name>(args…)` in EXPRESSION position — spawns a
    /// real OS thread that calls the named `pure fn` with the
    /// given (Copy-typed) argument values, returning a `Task<R>`
    /// handle (R = the callee's return type). Distinct from the
    /// existing STATEMENT-only block form `task <name> { body }`
    /// (`Stmt::TaskSpawn`), which is unchanged and still produces
    /// a payload-free `Task`. Reachable only from
    /// `parse_primary_expr` (e.g. the right side of a `let`), so
    /// there's no grammar overlap with the statement form's
    /// dispatch in `parse_stmt`. BUG-21 Path B.
    TaskSpawnCall {
        callee: String,
        callee_span: Span,
        args: Vec<Expr>,
    },
    /// `join <name>` in EXPRESSION position — consumes a
    /// `Task<R>` handle produced by `TaskSpawnCall`, blocking
    /// until the spawned thread finishes, and yields its `R`
    /// result. Distinct from the existing STATEMENT-only
    /// `join <name>;` (`Stmt::TaskJoin`), which stays valid for
    /// both `Task` and `Task<R>` (discarding the result in the
    /// latter case). BUG-21 Path B.
    TaskJoinExpr {
        name: String,
        name_span: Span,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub pattern_span: Span,
    /// Optional `if <guard>` condition between pattern and `then`.
    /// Guard is type-checked as Bool; arm body is wrapped in an
    /// assertion so guard failure aborts (SMT should prove guards
    /// always hold at their match point). M3.
    pub guard: Option<Expr>,
    pub body: Expr,
}

/// Match-arm pattern. T1.3 phase 1 ships payload-less variant
/// patterns, integer literal patterns, and the `_` catch-all.
/// T1.3 phase 2b adds `VariantWithBinding` for payloaded
/// destructures (`Some(x) then …`); the parser accepts the
/// syntax and the checker accepts the shape, but tagged-union
/// codegen still goes through the WIP gate until backend
/// support lands.
#[derive(Clone, Debug, PartialEq)]
pub enum Pattern {
    /// `EnumName.VariantName then …` — explicit enum variant.
    Variant { enum_name: String, variant: String },
    /// `EnumName.VariantName(binding) then …` — payloaded
    /// variant destructure. The single-binding form covers
    /// `Option<T>` / `Result<T, _>` / `Result<_, E>` patterns;
    /// multi-binding (tuple-style) variants are tracked
    /// separately. T1.3 phase 2b.
    VariantWithBinding {
        enum_name: String,
        variant: String,
        binding: String,
    },
    /// `42 then …` / `-1 then …` — integer literal
    /// pattern. Scrutinee must be an integer type; the
    /// match has no enum-style exhaustiveness check (a
    /// wildcard arm is required to cover the open set of
    /// integer values).
    Int(i128),
    /// `true then …` / `false then …` — bool literal
    /// pattern. Scrutinee must be `bool`. Exhaustiveness
    /// requires both arms OR a wildcard. T1.3 follow-up.
    Bool(bool),
    /// `"foo" then …` — string literal pattern. Scrutinee
    /// must be `Str` or `OwnedStr`; dispatch is via
    /// `strcmp`. A wildcard arm is required since the
    /// string space is open. T1.3 follow-up.
    Str(String),
    /// `3.14 then …` — float literal pattern. Scrutinee
    /// must be `f32` or `f64`; dispatch is via `==`.
    /// A wildcard arm is required since the float space
    /// is open. NaN scrutinees never match any literal arm
    /// (IEEE 754 `NaN != NaN`), so they fall through to
    /// the wildcard — documented as v1 limitation.
    /// Closure #278.
    Float(f64),
    /// `[a, b, .., x, y] then …` — slice/vec destructure.
    /// Scrutinee must be `Vec<T>` or `[T; N]`. `heads`
    /// are binding names (or `"_"`) for elements before the
    /// `..` rest marker; `tail` are binding names after `..`.
    /// `has_rest = false` means an exact-length pattern with
    /// no `..` (all elements in `heads`, `tail` is empty).
    /// At least one of `heads`/`tail` may be non-empty.
    /// v1 restriction: element type must be Copy. L1.
    Slice {
        heads: Vec<String>,
        tail: Vec<String>,
        has_rest: bool,
    },
    /// `_ then …` — catch-all that covers every remaining
    /// variant; must appear last in the arm list.
    Wildcard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinaryOp {
    /// Source-level spelling of a binary operator. Used by the
    /// pretty-printer and by the C backend; both happen to use the
    /// same set of symbols (Rust/C/most curly-brace languages
    /// agree on `+`, `==`, `<<`, etc.). Backend-specific lowering
    /// (e.g. LLVM `icmp eq` for `==`) is the backend's
    /// responsibility, not this enum's.
    pub fn display_symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitOr => "|",
            BinaryOp::BitXor => "^",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
        }
    }
}
