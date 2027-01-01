//! Regression tests for the 2026-12-31 Rust/C++ feature sweep (tutorial
//! advanced/14): each program must print the same output on both backends.
use std::process::Command;

fn run_both(tag: &str, src: &str, want: &str) {
    let path = std::env::temp_dir().join(format!("vani-sw-{}-{}.vani", tag, std::process::id()));
    std::fs::write(&path, src).unwrap();
    for extra in [None, Some("--backend=c")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_intentc"));
        cmd.arg("run").arg(&path);
        if let Some(e) = extra { cmd.arg(e); }
        let o = cmd.output().expect("run");
        let stdout = String::from_utf8_lossy(&o.stdout);
        assert!(o.status.success(), "{tag} {extra:?} failed: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(stdout.trim_end(), want.trim_end(), "{tag} {extra:?}");
    }
    let _ = std::fs::remove_file(&path);
}

fn rejects(tag: &str, src: &str, needle: &str) {
    let path = std::env::temp_dir().join(format!("vani-swr-{}-{}.vani", tag, std::process::id()));
    std::fs::write(&path, src).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_intentc")).arg("check").arg(&path).output().expect("check");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && err.contains(needle), "{tag}: {err}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn exhaustive_match_saturating_bitnot() {
    run_both("exhaustive_match_saturating_bitnot", r#"enum K { A, B(i64), C }
fn f(k: K) -> i64 { match k { K.A then { return 1; } K.B(n) then { return n; } K.C then { return 3; } } }
fn g(k: K) -> i64 { match k { K.A then { print "a"; } K.B(n) then { print "b", n; } } return 9; }
fn main() -> i64 {
  print f(K.A), f(K.B(7)), f(K.C), g(K.C);
  let a: u8 = 200;
  print saturating_add(a, 100) as i64, saturating_sub(a, 255) as i64, saturating_mul(a, 2) as i64;
  let s: i8 = 0 - 100;
  print saturating_add(s, 0 - 100) as i64, saturating_sub(s, 100) as i64, saturating_mul(s, s) as i64;
  let big: u64 = 18446744073709551615;
  print saturating_add(big, 1) == big, saturating_mul(big, big) == big;
  let m: i64 = 9223372036854775807;
  print saturating_add(m, 1) == m, saturating_mul(m, 0 - 2), saturating_sub(0 - m, 10);
  let st: u32 = 255;
  st = st & ~(15 << 4);
  print st as i64;
  let b: u8 = 0;
  b = ~b;
  print b as i64, (~(0 as u16)) as i64;
  return 0;
}
"#, "1 7 3 9\n255 0 255\n-128 -128 127\ntrue true\ntrue -9223372036854775808 -9223372036854775808\n15\n255 65535\n");
}

#[test]
fn nested_index_assign() {
    run_both("nested_index_assign", r#"fn next(c: mut ref Vec<i64>) -> i64 { push(c, 1); return len(c) as i64 - 1; }
fn main() -> i64 {
  let g: [[i64; 3]; 2] = [[0; 3]; 2];
  g[1][2] = 5;
  g[0][0] = g[1][2] + 1;
  print g[0][0], g[1][2], g[0][1];
  let v: Vec<Vec<i64>> = vec(vec(0, 0), vec(0, 0));
  v[1][0] = 9;
  print v[1][0], v[0][0];
  let c3: [[[i64; 2]; 2]; 2] = [[[0; 2]; 2]; 2];
  c3[1][0][1] = 4;
  print c3[1][0][1];
  let calls: Vec<i64> = vec_with_capacity(0);
  let h: [[i64; 2]; 2] = [[0; 2]; 2];
  h[next(mut ref calls)][1] = 3;
  print h[0][1], len(calls);
  return 0;
}
"#, "6 5 0\n9 0\n4\n3 1\n");
}

#[test]
fn array_of_arrays_fields_reassign() {
    run_both("array_of_arrays_fields_reassign", r#"struct Grid { cells: [[i64; 2]; 2] }
fn make() -> [[i64; 2]; 2] { return [[1, 2], [3, 4]]; }
fn total(g: [[i64; 2]; 2]) -> i64 { return g[0][0] + g[0][1] + g[1][0] + g[1][1]; }
fn sum_ref(g: ref [[i64; 2]; 2]) -> i64 { return g[1][1]; }
fn main() -> i64 {
  let a: [[i64; 2]; 2] = make();
  print total(a), sum_ref(ref a);
  let b: [[i64; 2]; 2] = [[0; 2]; 2];
  b = [[5, 6], [7, 8]];
  print b[1][0];
  b = a;
  print b[0][1];
  let gr: Grid = Grid { cells: [[9, 9], [9, 1]] };
  print gr.cells[1][1];
  let vs: Vec<[[i64; 2]; 2]> = vec(a, b);
  print vs[1][0][0];
  return 0;
}
"#, "10 4\n7\n2\n1\n1\n");
}

#[test]
fn mut_ref_array_param_nested() {
    run_both("mut_ref_array_param_nested", r#"fn fill(g: mut ref [[i64; 2]; 2], v: i64) { g[1][0] = v; g[0][1] = v + 1; }
fn main() -> i64 {
  let g: [[i64; 2]; 2] = [[0; 2]; 2];
  fill(mut ref g, 7);
  print g[1][0], g[0][1];
  return 0;
}
"#, "7 8\n");
}

#[test]
fn vec_of_vec_path_reads() {
    run_both("vec_of_vec_path_reads", r#"struct Bag { rows: Vec<Vec<i64>> }
fn rows() -> Vec<Vec<i64>> { return vec(vec(5, 6), vec(7, 8)); }
fn main() -> i64 {
  let v: Vec<Vec<i64>> = vec(vec(1, 2), vec(3, 4));
  print v[1][0], v[0][1];
  let w: Vec<Vec<Vec<i64>>> = vec(vec(vec(1, 2)), vec(vec(3), vec(4, 5)));
  print w[1][1][0];
  let b: Bag = Bag { rows: vec(vec(9), vec(10, 11)) };
  print b.rows[1][1];
  let t: (Vec<Vec<i64>>, i64) = (vec(vec(12)), 0);
  print t.0[0][0];
  let f: Vec<Vec<bool>> = vec(vec(true, false));
  print f[0][1];
  let s: Vec<Vec<f64>> = vec(vec(1.5));
  print s[0][0];
  return 0;
}
"#, "3 2\n4\n11\n12\nfalse\n1.5\n");
}

#[test]
fn interface_generic_types() {
    run_both("interface_generic_types", r#"interface Source {
  fn read(self: mut ref Self) -> Result<i64, Str>;
  fn peek(self: ref Self, k: Option<i64>) -> Option<i64>;
  fn all(self: ref Self) -> Vec<Option<i64>>;
  fn first(self: ref Self) -> Option<i64> { return self.peek(Option.Some(0)); }
}
struct Dev { n: i64 }
implement Source for Dev {
  fn read(self: mut ref Dev) -> Result<i64, Str> { self.n = self.n + 1; if self.n > 2 { return Result.Err("done"); } return Result.Ok(self.n); }
  fn peek(self: ref Dev, k: Option<i64>) -> Option<i64> { return option_map(k, fn(x: i64) -> i64 { return x + 100; }); }
  fn all(self: ref Dev) -> Vec<Option<i64>> { return vec(Option.Some(1), Option.None); }
}
methods on Dev { fn maybe(self: ref Dev) -> Option<i64> { return Option.Some(self.n); } }
fn main() -> i64 {
  let d: Dev = Dev { n: 0 };
  while let Result.Ok(v) = d.read() { print "read", v; }
  print option_unwrap_or(d.first(), 0 - 1), len(d.all()), option_unwrap_or(d.maybe(), 0);
  let s: Vec<dyn Source> = vec(Dev { n: 5 });
  for x in ref s { print option_unwrap_or(x.peek(Option.Some(1)), 0); }
  return 0;
}
"#, "read 1\nread 2\n100 2 3\n101\n");
}

#[test]
fn custom_iterator_option() {
    run_both("custom_iterator_option", r#"struct Counter { n: i64 }
interface Iter { fn next(self: mut ref Counter) -> Option<i64>; }
implement Iter for Counter { fn next(self: mut ref Counter) -> Option<i64> { if self.n >= 3 { return Option.None; } self.n = self.n + 1; return Option.Some(self.n); } }
fn main() -> i64 { let c: Counter = Counter { n: 0 }; while let Option.Some(v) = c.next() { print v; } return 0; }
"#, "1\n2\n3\n");
}

#[test]
fn box_list_match_ref_and_owned() {
    run_both("box_list_match_ref_and_owned", r#"enum List { End, Node(i64, Box<List>) }
fn sum_own(l: List) -> i64 {
  match l { List.End then { return 0; } List.Node(v, rest) then { return v + 1; } }
}
fn sum_ref(l: ref List) -> i64 {
  match l { List.End then { return 0; } List.Node(v, rest) then { return v + sum_ref(rest); } }
}
fn main() -> i64 {
  let a: List = List.Node(1, box(List.Node(2, box(List.End))));
  print sum_ref(ref a);
  print sum_own(List.Node(5, box(List.End)));
  if let List.Node(v, rest) = a { print "head", v; }
  return 0;
}
"#, "3\n6\nhead 1\n");
}

#[test]
fn mixed_enum_vec_set_clear() {
    run_both("mixed_enum_vec_set_clear", r#"enum M { S(OwnedStr), N(i64), P(i64, i64), V(Vec<i64>) }
struct H { tag: M, n: i64 }
fn show(m: ref M) -> i64 { match m { M.S(s) then { return len(s) as i64; } M.N(n) then { return n; } M.P(a, b) then { return a + b; } M.V(v) then { return len(v) as i64; } } }
fn main() -> i64 {
  let ms: Vec<M> = vec(M.S("ab" + ""), M.N(4), M.P(5, 6), M.V(vec(1, 2, 3)));
  push(mut ref ms, M.S("xyz" + ""));
  ms[0] = M.V(vec(9));
  let t: i64 = 0;
  for m in ref ms { t = t + show(ref m); }
  print t, len(ms);
  clear(mut ref ms);
  push(mut ref ms, M.N(1));
  print len(ms);
  let hs: Vec<H> = vec(H { tag: M.S("q" + ""), n: 1 });
  clear(mut ref hs);
  print len(hs);
  return 0;
}
"#, "22 5\n1\n0\n");
}

#[test]
fn sizes_padding_trees() {
    run_both("sizes_padding_trees", r#"struct Pad { a: u8, b: i64, c: u8 }
enum F { Nothing, Val(f64) }
enum M { S(OwnedStr), N(i64), P(i64, i64) }
enum T { Leaf(i64), Pair(Box<T>, Box<T>) }
fn total(t: ref T) -> i64 {
  match t { T.Leaf(v) then { return v; } T.Pair(l, r) then { return total(l) + total(r); } }
}
fn main() -> i64 {
  let b: Box<Pad> = box(Pad { a: 1, b: 2, c: 3 });
  print b.a, b.b, b.c;
  let f: Box<F> = box(F.Val(2.5));
  if let F.Val(x) = f { print x; }
  let ms: Vec<M> = vec(M.S("x" + "y"), M.N(4), M.P(5, 6));
  for m in ref ms { match m { M.S(s) then { print s; } M.N(n) then { print n; } M.P(a, c) then { print a + c; } } }
  let t: T = T.Pair(box(T.Leaf(1)), box(T.Pair(box(T.Leaf(2)), box(T.Leaf(3)))));
  print total(ref t);
  let moved: T = t;
  print total(ref moved);
  return 0;
}
"#, "1 2 3\n2.5\nxy\n4\n11\n6\n6\n");
}

#[test]
fn bitnot_and_shift_literals() {
    run_both("bitnot_and_shift_literals", r#"fn main() -> i64 {
  let st: u32 = 255;
  let a: u32 = st & ~15;
  let b: u32 = st & ~(15);
  let c: u32 = st & (15 << 4);
  let d: u32 = ~(15 << 4);
  print a as i64, b as i64, c as i64, d as i64;
  return 0;
}
"#, "240 240 240 4294967055\n");
}

// clone() deep-copies enums with mixed, Vec, Box and recursive payloads
// (it used to be rejected; before that it was shallow).
#[test]
fn clone_deep_copies_every_enum_shape() {
    run_both("clone_deep_enums", r#"
enum M { S(OwnedStr), N(i64), V(Vec<i64>), P(i64, OwnedStr) }
enum L { End, Node(i64, Box<L>) }
fn show(m: ref M) -> i64 { match m { M.S(s) then { return len(s) as i64; } M.N(n) then { return n; } M.V(v) then { return vec_sum(ref v); } M.P(a, t) then { return a + (len(t) as i64); } } }
fn sum(l: ref L) -> i64 { match l { L.End then { return 0; } L.Node(v, rest) then { return v + sum(rest); } } }
fn main() -> i64 {
  let a: Vec<M> = vec(M.S("abc" + ""), M.N(4), M.V(vec(1, 2, 3)), M.P(10, "xy" + ""));
  let b = clone(a);
  a[0] = M.N(100);
  clear(mut ref a);
  let t: i64 = 0;
  for m in ref b { t = t + show(ref m); }
  print t, len(a), len(b);
  let ls: Vec<L> = vec(L.Node(1, box(L.Node(2, box(L.End)))), L.End);
  let ls2 = clone(ls);
  ls[0] = L.End;
  print sum(ref ls2[0]), sum(ref ls[0]);
  return 0;
}
"#, "25 0 4\n3 0\n");
}

#[test]
fn call_rooted_index_path_rejected() {
    rejects("call_rooted_index_path_rejected", r#"fn rows() -> Vec<Vec<i64>> { return vec(vec(5, 6), vec(7, 8)); }
fn main() -> i64 { print rows()[1][0]; return 0; }
"#, "non-Copy by value");
}

#[test]
fn non_copy_row_in_call_arg_rejected() {
    rejects("non_copy_row_in_call_arg_rejected", r#"fn first(v: Vec<i64>) -> (i64, Vec<i64>) { return (v[0], v); }
fn main() -> i64 {
  let rows: Vec<Vec<i64>> = vec(vec(1, 2));
  let x = first(rows[0]).0;
  return 0;
}
"#, "non-Copy by value");
}


fn big_o(tag: &str, src: &str) -> String {
    let path = std::env::temp_dir().join(format!("vani-bo-{}-{}.vani", tag, std::process::id()));
    std::fs::write(&path, src).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_intentc")).arg("check").arg("--big-o=force").arg(&path).output().expect("check");
    let _ = std::fs::remove_file(&path);
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

// Big-O analyser sweep (2026-12-31): calls inside print / conditions /
// loop bounds / tasks count; callers of recursive fns are recursive (was
// O(n^99)); dyn and function-pointer calls are unknown; halving and
// doubling loops are O(log n).
#[test]
fn big_o_sweep_shapes() {
    let r = big_o("b08_recursive_caller", r#"fn f(n: i64) -> i64 { if n < 2 { return n; } return f(n - 1) + f(n - 2); }
fn main() -> i64 { print f(10); return 0; }
"#);
    assert!(r.contains("fn main: O(recursive)"), "b08_recursive_caller: {r}");
    let r = big_o("b09_recursive_in_loop", r#"fn f(n: i64) -> i64 { if n < 2 { return n; } return f(n - 1); }
fn main() -> i64 { let t: i64 = 0; for i from 0 to 10 { t = t + f(i); } print t; return 0; }
"#);
    assert!(r.contains("fn main: O(recursive)"), "b09_recursive_in_loop: {r}");
    let r = big_o("b16_mutual_rec", r#"fn ev(n: i64) -> bool { if n == 0 { return true; } return od(n - 1); }
fn od(n: i64) -> bool { if n == 0 { return false; } return ev(n - 1); }
fn main() -> i64 { print ev(10); return 0; }
"#);
    assert!(r.contains("fn main: O(recursive)"), "b16_mutual_rec: {r}");
    let r = big_o("b19_dyn_loop", r#"interface W { fn work(self: ref Self) -> i64; }
struct A { n: i64 }
implement W for A { fn work(self: ref A) -> i64 { let t: i64 = 0; for i from 0 to self.n { t = t + i; } return t; } }
fn main() -> i64 { let v: Vec<dyn W> = vec(A { n: 3 }); let t: i64 = 0; for x in ref v { t = t + x.work(); } print t; return 0; }
"#);
    assert!(r.contains("fn main: O(?)"), "b19_dyn_loop: {r}");
    let r = big_o("b21_quad_call_chain", r#"fn inner(n: i64) -> i64 { let t: i64 = 0; for i from 0 to n { t = t + i; } return t; }
fn mid(n: i64) -> i64 { let t: i64 = 0; for i from 0 to n { t = t + inner(n); } return t; }
fn main() -> i64 { print mid(5); return 0; }
"#);
    assert!(r.contains("fn main: O(n²)"), "b21_quad_call_chain: {r}");
    let r = big_o("b23_fnptr_loop", r#"fn g(n: i64) -> i64 { let t: i64 = 0; for i from 0 to n { t = t + i; } return t; }
fn main() -> i64 { let f: fn(i64) -> i64 = g; let t: i64 = 0; for i from 0 to 10 { t = t + f(i); } print t; return 0; }
"#);
    assert!(r.contains("fn main: O(?)"), "b23_fnptr_loop: {r}");
    let r = big_o("b25_task", r#"fn work(n: i64) -> i64 { let t: i64 = 0; for i from 0 to n { t = t + i; } return t; }
fn main() -> i64 { let a: Task<i64> = task work(10); print join a; return 0; }
"#);
    assert!(r.contains("fn main: O(n)"), "b25_task: {r}");
    let r = big_o("b05_while_halving", r#"fn main() -> i64 { let n: i64 = 1024; let c: i64 = 0; while n > 1 { n = n / 2; c = c + 1; } print c; return 0; }
"#);
    assert!(r.contains("fn main: O(log n)"), "b05_while_halving: {r}");
    let r = big_o("b28_doubling", r#"fn f(n: i64) -> i64 { let i: i64 = 1; let c: i64 = 0; while i < n { i = i * 2; c = c + 1; } return c; }
fn main() -> i64 { print f(100); return 0; }
"#);
    assert!(r.contains("fn f: O(log n)"), "b28_doubling: {r}");
    let r = big_o("b29_halving_nested_bad", r#"fn f(n: i64) -> i64 { let i: i64 = n; let c: i64 = 0; while i > 1 { i = i / 2; if c < 3 { i = i + 1; } c = c + 1; } return c; }
fn main() -> i64 { print f(100); return 0; }
"#);
    assert!(r.contains("fn f: O(n)"), "b29_halving_nested_bad: {r}");
    let r = big_o("b30_log_in_loop", r#"fn f(n: i64) -> i64 { let t: i64 = 0; for k from 0 to n { let i: i64 = n; while i > 1 { i = i >> 1; t = t + 1; } } return t; }
fn main() -> i64 { print f(64); return 0; }
"#);
    assert!(r.contains("fn f: O(n log n)"), "b30_log_in_loop: {r}");
    let r = big_o("b33_recursion_in_print", r#"fn f(n: i64) -> i64 { if n < 1 { return 0; } print f(n - 1); return n; }
fn main() -> i64 { print f(3); return 0; }
"#);
    assert!(r.contains("fn f: O(recursive)"), "b33_recursion_in_print: {r}");
    let r = big_o("b34_loop_in_cond", r#"fn big(n: i64) -> i64 { let t: i64 = 0; for i from 0 to n { t = t + i; } return t; }
fn main() -> i64 { let n: i64 = 3; if big(n) > 2 { print 1; } return 0; }
"#);
    assert!(r.contains("fn main: O(n)"), "b34_loop_in_cond: {r}");
    let r = big_o("b35_while_cond_call", r#"fn big(n: i64) -> i64 { let t: i64 = 0; for i from 0 to n { t = t + i; } return t; }
fn f(n: i64) -> i64 { let k: i64 = 0; while big(k) < n { k = k + 1; } return k; }
fn main() -> i64 { print f(10); return 0; }
"#);
    assert!(r.contains("fn f: O(n²)"), "b35_while_cond_call: {r}");
}

// `ref v[i]`: a shared borrow of a Vec / array element.
#[test]
fn ref_of_indexed_element() {
    run_both("ref_index", r#"struct P { x: i64, s: OwnedStr }
fn sum(v: ref Vec<i64>) -> i64 { return vec_sum(v); }
fn px(p: ref P) -> i64 { return p.x + (len(p.s) as i64); }
fn first(a: ref [i64; 3]) -> i64 { return a[0]; }
fn main() -> i64 {
  let rows: Vec<Vec<i64>> = vec(vec(1, 2), vec(3, 4, 5));
  print sum(ref rows[1]);
  let ps: Vec<P> = vec(P { x: 1, s: "ab" + "" }, P { x: 7, s: "xyz" + "" });
  print px(ref ps[1]);
  let g: [[i64; 3]; 2] = [[1, 2, 3], [4, 5, 6]];
  print first(ref g[1]);
  return 0;
}
"#, "12\n10\n4\n");
}
