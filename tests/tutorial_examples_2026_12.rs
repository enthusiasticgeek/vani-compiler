//! Tutorial examples added 2026-12-03 for the 2026-12-01/02 language
//! changes (const expressions, `mut ref` -> `ref` coercion, static storage
//! and the address builtins). Each program is copied verbatim from its
//! chapter; it must compile and print exactly what the chapter shows, on
//! both backends. If a chapter's example changes, update it here too.
use std::process::Command;

fn run_both(tag: &str, src: &str, want: &str) {
    let path = std::env::temp_dir().join(format!("vani-tut-{}-{}.vani", tag, std::process::id()));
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

#[test]
fn tutorial_constants() {
    // beginner/02_variables.md
    run_both("constants", r#"intent "Lesson 2 -- constants.";

const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = SECONDS_PER_MINUTE * 60;
const TICK_US: u32 = (1000000 / TICK_HZ) as u32;   // TICK_HZ is declared below: order doesn't matter
const TICK_HZ: i64 = 1000;
const READY: u32 = (1 as u32) << (3 as u32);       // bit 3
const ERROR: u32 = (1 as u32) << (7 as u32);       // bit 7
const WATCH_MASK: u32 = READY | ERROR;

fn main() -> i64 {
  print "seconds per hour:", SECONDS_PER_HOUR;
  print "tick length (us):", TICK_US as i64;
  print "watch mask:", WATCH_MASK as i64;
  return 0;
}
"#, r#"seconds per hour: 3600
tick length (us): 1000
watch mask: 136
"#);
}

#[test]
fn tutorial_mut_ref_coerces_to_ref() {
    // intermediate/03_affine.md
    run_both("mut_ref_coerces_to_ref", r#"intent "Intermediate 3 -- a mut ref can be passed where a ref is expected.";

struct Pair { a: i64, b: i64 }

fn sum_pair(p: ref Pair) -> i64 {
  return p.a + p.b;
}

// Takes write access, doubles both fields, then hands the same borrow on
// to a function that only needs to read: `mut ref Pair` -> `ref Pair`.
fn double_and_sum(p: mut ref Pair) -> i64 {
  p.a = p.a * 2;
  p.b = p.b * 2;
  return sum_pair(p);
}

fn main() -> i64 {
  let pair: Pair = Pair { a: 3, b: 4 };
  print "doubled sum =", double_and_sum(mut ref pair);
  print "pair.a =", pair.a;
  return 0;
}
"#, r#"doubled sum = 14
pair.a = 6
"#);
}

#[test]
fn tutorial_static_storage_and_callbacks() {
    // advanced/04_embedded.md
    run_both("static_storage_and_callbacks", r#"intent "Advanced 4 -- module-level storage, raw buffers, callback tables.";

// 16 zeroed bytes of module-level storage. COUNTERS is its address (i64).
static COUNTERS: [u8; 16];
// Initial contents: "hi!" -- the remaining 5 bytes stay zero.
static GREETING: [u8; 8] = [0x68, 0x69, 0x21];
// A DMA control block on the BCM2835 must be 32-byte aligned.
#[align(32)]
static CONTROL_BLOCK: [u8; 32];

fn bump(i: i64) -> u32 {
  let a: i64 = COUNTERS + i * 4;
  let v: u32 = mmio_read_u32(a) + (1 as u32);
  let _ = mmio_write_u32(a, v);
  return v;
}

// A whole-program-lifetime buffer can be handed out as a typed reference.
fn greeting() -> ref [u8; 8] { return addr_view(GREETING, 8); }

fn on_low(x: u32) -> i64 { return (x as i64) * 2; }
fn on_high(x: u32) -> i64 { return (x as i64) + 100; }

fn main() -> i64 {
  let _ = bump(0);
  let _ = bump(0);
  let _ = bump(2);
  print "counter 0:", mmio_read_u32(COUNTERS) as i64;
  print "counter 2:", mmio_read_u32(COUNTERS + 8) as i64;

  let g: ref [u8; 8] = greeting();
  print "second byte:", g[1] as i64;          // 0x69 = 105
  print "aligned:", (CONTROL_BLOCK % 32) == 0;

  // A one-word lock: compare-and-swap returns the OLD value.
  let lock: i64 = COUNTERS + 12;
  print "first try got it:", atomic_cas_u32(lock, 0 as u32, 1 as u32) == (0 as u32);
  print "second try got it:", atomic_cas_u32(lock, 0 as u32, 1 as u32) == (0 as u32);
  memory_barrier();   // order the stores above before anything that follows

  // A callback table: function values stored as addresses.
  let table: [i64; 2] = [on_low as i64, on_high as i64];
  let f: fn(u32) -> i64 = table[1] as fn(u32) -> i64;
  print "handler 1 says:", f(5 as u32);
  return 0;
}
"#, r#"counter 0: 2
counter 2: 1
second byte: 105
aligned: true
first try got it: true
second try got it: false
handler 1 says: 105
"#);
}
