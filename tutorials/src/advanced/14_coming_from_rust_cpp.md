# Advanced 14 -- Coming from Rust or C++: what vāṇी does instead

> **Learning goal**: for each Rust or C++ feature vāṇी leaves out
> (lifetime annotations, `Rc`/`shared_ptr`, `Weak`, raw back-pointers,
> inheritance, exceptions), know what you write instead, what it costs at
> run time, and see it all in one complete program: a USB plug-and-play
> Observer.

If you come from Rust or C++, the first week with vāṇी is mostly finding
out that a familiar tool is missing. This chapter is the map. Each row
names the tool, what vāṇी gives you instead, and the primer that explains
it in depth. Then a full program shows the replacements working together,
and the last section measures them.

## The map

| Rust / C++ | vāṇी instead | What it costs | Primer |
|---|---|---|---|
| Lifetime annotations `'a` | Implicit lifetimes: a returned `ref` borrows from the single `ref` parameter. Two or more `ref` parameters cannot return a `ref`. | Nothing at run time; the check is in the compiler | [3e Lifetimes](../intermediate/03e_lifetimes_primer.md) |
| Move semantics, `std::move` | Affine ownership: an owned value is used at most once, and a use moves it | Nothing; a move is a copy of the handle bytes | [3 Affine](../intermediate/03_affine.md) |
| RAII destructors, `Drop` | Scope-exit drops are generated for owned values (`Vec`, `OwnedStr`, `Box`, owning structs and enums) | The same `free` calls you would write by hand | [3a Box and RAII](../intermediate/03a_box_raii_primer.md) |
| `Rc<T>`, `shared_ptr<T>` | One owner plus borrowing, or an index (handle) into a collection that owns the data | No reference counts, no atomic increments | [3c Shared ownership](../intermediate/03c_shared_ownership_primer.md) |
| `Weak<T>`, `weak_ptr<T>`, observer back-pointers | Generation-checked handles: `(slot, generation)`. A stale handle is detected, not dereferenced | One extra compare per access | [3d Cyclic references](../intermediate/03d_cyclic_references_primer.md) |
| Parent/child pointer graphs | Indices into a `Vec`, or `Pool<T>` + `Handle<T>` | Same as above | [3d Cyclic references](../intermediate/03d_cyclic_references_primer.md) |
| Virtual methods, inheritance | Closed set of types: an `enum` and `match`. Open set: `interface` + `dyn Iface` | `match`: a compare and jump. `dyn`: one indirect call | [4a dyn primer](../intermediate/04a_dyn_iface_primer.md), [5 dyn](../intermediate/05_dyn.md) |
| `std::function`, callbacks | Function pointers `fn(T) -> U`, and closures | One indirect call | [6a Closures](../intermediate/06a_closures_primer.md) |
| Exceptions, `?` | `Result<T, E>` and `try` | A tag check on return; no unwinding tables | [10a Result and try](../intermediate/10a_result_try_primer.md) |
| `Arc<Mutex<T>>`, `Arc<AtomicI64>` | The owner keeps the `Mutex<T>` or `Atomic<T>`; tasks borrow it with `ref` and are joined before the owner's scope ends | No reference count; the lock or atomic instruction is the same | this chapter, [3c Pattern 5](../intermediate/03c_shared_ownership_primer.md) |
| `HashMap`, `unordered_map` | Built-in `HashMap<K, V>` (`hashmap_new`, `hashmap_insert`, `hashmap_get`, ...), plus `HashSet`, `BTreeMap`, `BTreeSet` | Same as Rust's: a hash table | this chapter |
| `Box<dyn Trait>` in a `Vec` | `Vec<dyn Iface>`: the Vec owns a heap copy of each element | One `malloc` per stored element | this chapter |

The rows share one idea. Rust and C++ let several places point at the
same object and then need extra machinery (reference counts, weak
pointers, lifetime annotations) to keep those pointers safe. vāṇी keeps
one owner per object and has everybody else hold either a short borrow
or a checked index. Most of the machinery is then unnecessary.

## The example: USB plug-and-play

The classic C++ design for hotplug is an Observer: a device manager
holds a list of `Listener*` (or `shared_ptr<Listener>`), and every device
object hands out raw pointers. That design has three well-known bugs:

1. A listener unsubscribes **while** the manager loops over the list,
   which invalidates the iterator.
2. A listener holds a pointer to a device after the device is unplugged
   (use-after-free), or, worse, after a **new** device reuses the same
   memory, so the old pointer silently talks to the wrong device.
3. Listener and manager point at each other, so with `shared_ptr` the
   cycle never frees, and with raw pointers nobody knows who frees.

Here is the same system in vāṇी, where none of the three can happen:

- Devices live in a **bus** that owns them. Everyone else holds a
  `DevHandle { slot, gen }`. Unplugging bumps the slot's generation,
  so every old handle stops matching. That covers bug 2: the handle is
  checked, and a stale one becomes an error value.
- Listeners live in a **registry** that owns them, with stable
  `ListenerId`s. The dispatch loop collects unsubscribe requests and
  applies them after the loop. That covers bug 1.
- Nothing points back at anything, so there is no cycle to leak. That
  covers bug 3.
- The listener kinds are a closed set we control, so they are an `enum`
  and dispatch is a `match`, with no vtable.

```vani
// USB hotplug: devices attach and detach at runtime; listeners of
// different kinds react; a stale handle to an unplugged device is caught.

// ---- device kinds and events ----
enum Kind { Keyboard, Storage, Audio }

fn kind_name(k: Kind) -> Str {
  return match k { Kind.Keyboard then "keyboard", Kind.Storage then "storage", Kind.Audio then "audio" };
}

enum Event { Attached(i64, Kind), Detached(i64), Data(i64, i64) }

// ---- the bus: a slot pool with generation counters ----
// A DevHandle is (slot index, generation). Unplugging a device bumps the
// slot's generation, so every old handle to it stops matching.
struct DevHandle { slot: i64, gen: i64 }

struct Bus {
  gens: Vec<i64>,
  alive: Vec<bool>,
  kinds: Vec<Kind>,
  bytes: Vec<i64>,
}

fn bus_new() -> Bus {
  let g: Vec<i64> = vec_with_capacity(0);
  let a: Vec<bool> = vec_with_capacity(0);
  let k: Vec<Kind> = vec_with_capacity(0);
  let n: Vec<i64> = vec_with_capacity(0);
  return Bus { gens: g, alive: a, kinds: k, bytes: n };
}

// Attach: reuse a free slot if there is one, else grow.
fn attach(b: mut ref Bus, k: Kind) -> DevHandle {
  let i: i64 = 0;
  while i < (len(b.alive) as i64) {
    if !b.alive[i] {
      b.alive[i] = true;
      b.kinds[i] = k;
      b.bytes[i] = 0;
      return DevHandle { slot: i, gen: b.gens[i] };
    }
    i = i + 1;
  }
  push(mut ref b.gens, 0);
  push(mut ref b.alive, true);
  push(mut ref b.kinds, k);
  push(mut ref b.bytes, 0);
  return DevHandle { slot: i, gen: 0 };
}

fn valid(b: ref Bus, h: DevHandle) -> bool {
  return h.slot >= 0 && h.slot < (len(b.alive) as i64) && b.alive[h.slot] && b.gens[h.slot] == h.gen;
}

// Detach: free the slot and bump its generation.
fn detach(b: mut ref Bus, h: DevHandle) -> bool {
  if !valid(b, h) { return false; }
  b.alive[h.slot] = false;
  b.gens[h.slot] = b.gens[h.slot] + 1;
  return true;
}

// Every access through a handle is checked: a stale handle is an error
// value, never a read of whatever device now sits in that slot.
fn write_bytes(b: mut ref Bus, h: DevHandle, n: i64) -> Result<i64, Str> {
  if !valid(b, h) { return Result.Err("stale handle: device was unplugged"); }
  b.bytes[h.slot] = b.bytes[h.slot] + n;
  return Result.Ok(b.bytes[h.slot]);
}

// ---- listeners: a registry with stable ids ----
// Closed set of listener kinds -> an enum (match dispatch, no vtable).
enum ListenerKind { Logger, AutoMount, Mixer }

// What a listener asks the registry to do after handling an event.
enum Action { Keep, Unsubscribe }

struct ListenerId { slot: i64, gen: i64 }

struct Registry {
  gens: Vec<i64>,
  alive: Vec<bool>,
  kinds: Vec<ListenerKind>,
  seen: Vec<i64>,
}

fn registry_new() -> Registry {
  return Registry { gens: vec_with_capacity(0), alive: vec_with_capacity(0), kinds: vec_with_capacity(0), seen: vec_with_capacity(0) };
}

fn subscribe(r: mut ref Registry, k: ListenerKind) -> ListenerId {
  push(mut ref r.gens, 0);
  push(mut ref r.alive, true);
  push(mut ref r.kinds, k);
  push(mut ref r.seen, 0);
  return ListenerId { slot: (len(r.alive) as i64) - 1, gen: 0 };
}

fn unsubscribe(r: mut ref Registry, id: ListenerId) -> bool {
  if id.slot < 0 || id.slot >= (len(r.alive) as i64) { return false; }
  if !r.alive[id.slot] || r.gens[id.slot] != id.gen { return false; }
  r.alive[id.slot] = false;
  r.gens[id.slot] = r.gens[id.slot] + 1;
  return true;
}

// One listener reacting to one event. Its state (the `seen` counter)
// lives in the registry, indexed by slot -- no shared pointer needed.
fn handle(r: mut ref Registry, slot: i64, ev: ref Event) -> Action {
  r.seen[slot] = r.seen[slot] + 1;
  let k: ListenerKind = r.kinds[slot];
  match k {
    ListenerKind.Logger then {
      match ev {
        Event.Attached(s, kind) then { print "  [log] attach slot", s, kind_name(kind); }
        Event.Detached(s) then { print "  [log] detach slot", s; }
        Event.Data(s, n) then { print "  [log] data slot", s, n; }
      }
    }
    ListenerKind.AutoMount then {
      if let Event.Attached(s, kind) = ev {
        match kind { Kind.Storage then { print "  [mount] mounting slot", s; } _ then { } }
      }
    }
    ListenerKind.Mixer then {
      // A one-shot listener: it unsubscribes itself after its first event.
      print "  [mixer] first event seen, unsubscribing";
      return Action.Unsubscribe;
    }
  }
  return Action.Keep;
}

// Dispatch to every live listener. Unsubscribe requests made DURING the
// loop are collected and applied after it, so the loop never walks a
// list that is changing under it.
fn dispatch(r: mut ref Registry, ev: Event) -> i64 {
  let drop_later: Vec<i64> = vec_with_capacity(0);
  let n: i64 = len(r.alive) as i64;
  let i: i64 = 0;
  let delivered: i64 = 0;
  while i < n {
    if r.alive[i] {
      let a: Action = handle(r, i, ref ev);
      delivered = delivered + 1;
      match a { Action.Unsubscribe then { push(mut ref drop_later, i); } Action.Keep then { } }
    }
    i = i + 1;
  }
  for s in ref drop_later {
    let _ = unsubscribe(r, ListenerId { slot: s, gen: r.gens[s] });
  }
  return delivered;
}

fn main() -> i64 {
  let bus: Bus = bus_new();
  let reg: Registry = registry_new();
  let _log: ListenerId = subscribe(mut ref reg, ListenerKind.Logger);
  let _mnt: ListenerId = subscribe(mut ref reg, ListenerKind.AutoMount);
  let _mix: ListenerId = subscribe(mut ref reg, ListenerKind.Mixer);

  print "plug in a keyboard and a disk";
  let kb: DevHandle = attach(mut ref bus, Kind.Keyboard);
  let n1: i64 = dispatch(mut ref reg, Event.Attached(kb.slot, Kind.Keyboard));
  print "delivered to", n1, "listeners";
  let disk: DevHandle = attach(mut ref bus, Kind.Storage);
  let n2: i64 = dispatch(mut ref reg, Event.Attached(disk.slot, Kind.Storage));
  print "delivered to", n2, "listeners";

  print "write to the disk";
  match write_bytes(mut ref bus, disk, 512) {
    Result.Ok(v) then { let _ = dispatch(mut ref reg, Event.Data(disk.slot, v)); }
    Result.Err(e) then { print e; }
  }

  print "unplug the disk, plug in a microphone";
  let _ = detach(mut ref bus, disk);
  let _ = dispatch(mut ref reg, Event.Detached(disk.slot));
  let mic: DevHandle = attach(mut ref bus, Kind.Audio);
  let _ = dispatch(mut ref reg, Event.Attached(mic.slot, Kind.Audio));
  print "mic got slot", mic.slot, "generation", mic.gen;

  print "an old disk handle is caught, not misused";
  match write_bytes(mut ref bus, disk, 512) {
    Result.Ok(v) then { print "wrote", v; }
    Result.Err(e) then { print "error:", e; }
  }
  return 0;
}
```

Output (identical on the LLVM and C backends):

```text
plug in a keyboard and a disk
  [log] attach slot 0 keyboard
  [mixer] first event seen, unsubscribing
delivered to 3 listeners
  [log] attach slot 1 storage
  [mount] mounting slot 1
delivered to 2 listeners
write to the disk
  [log] data slot 1 512
unplug the disk, plug in a microphone
  [log] detach slot 1
  [log] attach slot 1 audio
mic got slot 1 generation 1
an old disk handle is caught, not misused
error: stale handle: device was unplugged
```

The last two lines are the point of the example. The microphone was
given slot 1, the slot the disk used. In C++ an old `Device*` to the disk
would now talk to the microphone. Here the old handle still says
generation 0, the slot says generation 1, and `write_bytes` returns
`Result.Err` instead of touching the wrong device.

Two smaller things to notice:

- `handle` takes the event as `ev: ref Event` and matches on it directly
  (`match ev { .. }` and `if let Event.Attached(s, kind) = ev`). A `ref`
  to an enum can be matched without copying it.
- Per-listener state (the `seen` counter) lives in a parallel `Vec` in the
  registry, indexed by slot. A listener needs no pointer to its own state.

### When the set of listeners is open: `dyn`

If third-party code must add new listener types that your code has never
seen, an `enum` can't list them. That is what `interface` and `dyn` are
for, and they play the role of a C++ abstract base class:

```vani
// Open set of plugins (third-party code adds new types): dyn Iface.
interface Plugin {
  fn on_attach(self: Self, slot: i64) -> i64;
}
struct Blinker { led: i64 }
struct Counter { start: i64 }
implement Plugin for Blinker {
  fn on_attach(self: Blinker, slot: i64) -> i64 { print "  [blinker] led", self.led, "blinks for slot", slot; return 1; }
}
implement Plugin for Counter {
  fn on_attach(self: Counter, slot: i64) -> i64 { print "  [counter] device number", self.start + slot; return 0; }
}
fn main() -> i64 {
  let plugins: Vec<dyn Plugin> = vec(Blinker { led: 3 }, Counter { start: 100 });
  let wants_more: i64 = 0;
  for p in plugins { wants_more = wants_more + p.on_attach(2); }
  print "plugins asking for more events:", wants_more;
  return 0;
}
```

```text
  [blinker] led 3 blinks for slot 2
  [counter] device number 102
plugins asking for more events: 1
```

A `Vec<dyn Plugin>` **owns** its elements. Pushing a value copies it to
the heap, and the Vec frees every element when it is dropped, like a
`Vec<Box<dyn Trait>>` in Rust. So you can build the list in one function,
return it, and keep using it.

Here `on_attach` takes `self` by value, which is fine because `Blinker`
and `Counter` hold only plain numbers. If a type owns heap memory (an
`OwnedStr` or `Vec` field), declare the method `self: ref Self`. The
compiler rejects the by-value form for such a type, because each call
through the interface would free the object's fields. Rust has the same
rule for calls through `&dyn Trait`.

### Matching through a borrow

Both `if let` and `match` accept a `ref` to an enum, including variants
that own a string or a Vec. The bindings are read-only views into the
borrowed value; nothing is copied or moved out:

```vani
enum E { N(i64), S(OwnedStr), V(Vec<i64>), P(i64, i64), Q(OwnedStr, Vec<i64>), Z }
fn show(e: ref E) {
  if let E.N(v) = e { print "n", v; }
  if let E.S(t) = e { print "s", t; }
  if let E.V(v) = e { print "v", len(v); }
  if let E.P(a, b) = e { print "p", a + b; }
  if let E.Q(t, v) = e { print "q", t, len(v); }
  match e { E.Z then { print "z"; } _ then { print "-"; } }
}
fn main() -> i64 {
  show(ref E.N(3)); show(ref E.S("hi" + "")); show(ref E.V(vec(1, 2))); show(ref E.P(2, 5)); show(ref E.Q("q" + "", vec(9))); let z: E = E.Z; show(ref z);
  return 0;
}
```

```text
n 3
-
s hi
-
v 2
-
p 7
-
q q 1
-
z
```

## Side by side

Each pair below shows a Rust or C++ snippet, then the same idea written
in vāṇी as a complete program with its output (both backends print the
same thing). The note after each pair explains what changes.

### Lifetime annotations

Rust:

```rust
fn longer<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.len() >= b.len() { a } else { b }
}
```

vāṇी:

```vani
// Two ref parameters can't return a ref: return WHICH one instead.
fn longer_index(a: Str, b: Str) -> i64 {
  if len(a) >= len(b) { return 0; }
  return 1;
}
fn main() -> i64 {
  let a: Str = "plug";
  let b: Str = "unplug";
  if longer_index(a, b) == 0 { print a; } else { print b; }
  return 0;
}
```

```text
unplug
```

A function with two `ref` parameters can't return a `ref`, because the compiler wouldn't know which owner the result borrows from. Return *which* argument instead (an index or a `bool`) and pick at the call site. With exactly one `ref` parameter, returning a `ref` works with no annotation ([3e](../intermediate/03e_lifetimes_primer.md)).

### `Rc<RefCell<T>>` / `shared_ptr<T>` for shared state

Rust:

```rust
let stats = Rc::new(RefCell::new(Stats::default()));
let a = Rc::clone(&stats);           // count = 2
a.borrow_mut().attached += 1;        // run-time borrow check
```

vāṇी:

```vani
// One owner; whoever needs to change it gets a mut ref for the call.
struct Stats { attached: i64, detached: i64 }
fn on_attach(s: mut ref Stats) { s.attached = s.attached + 1; }
fn on_detach(s: mut ref Stats) { s.detached = s.detached + 1; }
fn main() -> i64 {
  let s: Stats = Stats { attached: 0, detached: 0 };
  on_attach(mut ref s); on_attach(mut ref s); on_detach(mut ref s);
  print "attached", s.attached, "detached", s.detached;
  return 0;
}
```

```text
attached 2 detached 1
```

There is one owner. A function that needs to change the value takes `mut ref` for the length of the call. No reference count and no run-time borrow flag: the compiler proves at compile time that there is only one writer at a time.

### `Weak<T>` parent pointers in a tree

Rust:

```rust
struct Node {
    name: String,
    parent: Option<Weak<RefCell<Node>>>,
    children: Vec<Rc<RefCell<Node>>>,
}
```

vāṇी:

```vani
// Parent links are indices into the Vec that owns every node.
struct Node { name: Str, parent: i64 }   // -1 = no parent
fn path(nodes: ref Vec<Node>, i: i64) -> i64 {
  let depth: i64 = 0;
  let k: i64 = i;
  while k != 0 - 1 { print nodes[k].name; k = nodes[k].parent; depth = depth + 1; }
  return depth;
}
fn main() -> i64 {
  let nodes: Vec<Node> = vec(Node { name: "root hub", parent: 0 - 1 }, Node { name: "hub 2", parent: 0 }, Node { name: "keyboard", parent: 1 });
  let d: i64 = path(ref nodes, 2);
  print "depth", d;
  return 0;
}
```

```text
keyboard
hub 2
root hub
depth 3
```

The `Vec` owns every node and a parent link is a plain index. Walking up the tree is a loop over indices, with no `upgrade()` that can fail. If nodes can be removed, use generation-checked handles as in the hotplug example above.

### A base class with virtual methods

C++:

```cpp
struct Device {
    virtual const char* name() const = 0;
    virtual int power_ma() const = 0;
    virtual ~Device() = default;
};
struct Keyboard : Device { int leds; /* overrides */ };
std::vector<std::unique_ptr<Device>> devs;
```

vāṇी:

```vani
// A base class with virtual methods -> an interface; each type implements it.
interface Device {
  fn name(self: Self) -> Str;
  fn power_ma(self: Self) -> i64;
}
struct Keyboard { leds: i64 }
struct Disk { spinning: bool }
implement Device for Keyboard {
  fn name(self: Keyboard) -> Str { return "keyboard"; }
  fn power_ma(self: Keyboard) -> i64 { return 50 + self.leds * 5; }
}
implement Device for Disk {
  fn name(self: Disk) -> Str { return "disk"; }
  fn power_ma(self: Disk) -> i64 { if self.spinning { return 500; } return 100; }
}
fn main() -> i64 {
  let devs: Vec<dyn Device> = vec(Keyboard { leds: 3 }, Disk { spinning: true });
  let total: i64 = 0;
  for d in ref devs { print d.name(), d.power_ma(); total = total + d.power_ma(); }
  print "total mA", total;
  return 0;
}
```

```text
keyboard 65
disk 500
total mA 565
```

The abstract base class becomes an `interface`, and each type `implement`s it. `Vec<dyn Device>` owns its elements, like `vector<unique_ptr<Device>>`. There is no inheritance of fields: shared data goes in a struct that each type contains.

### Exceptions

C++:

```cpp
int parse_port(int p) {
    if (p < 1 || p > 4) throw std::out_of_range("no such port");
    return p;
}
int power_on(int p) { return parse_port(p) * 100; }  // throws through
try { power_on(9); } catch (const std::exception& e) { /* ... */ }
```

vāṇी:

```vani
// throw/catch -> Result; `try` passes an error up like Rust's `?`.
fn parse_port(p: i64) -> Result<i64, Str> {
  if p < 1 || p > 4 { return Result.Err("no such port"); }
  return Result.Ok(p);
}
fn power_on(p: i64) -> Result<i64, Str> {
  let port = try parse_port(p);
  return Result.Ok(port * 100);
}
fn main() -> i64 {
  match power_on(2) { Result.Ok(v) then { print "ok", v; } Result.Err(e) then { print "error:", e; } }
  match power_on(9) { Result.Ok(v) then { print "ok", v; } Result.Err(e) then { print "error:", e; } }
  return 0;
}
```

```text
ok 200
error: no such port
```

An error is a value: `Result<T, E>`. `try` returns the error to the caller, like Rust's `?`, and the caller must `match` it. Nothing unwinds the stack, so the error path is visible in every function's signature ([10a](../intermediate/10a_result_try_primer.md)).

### Operator overloading

C++:

```cpp
V2 operator+(V2 a, V2 b) { return {a.x + b.x, a.y + b.y}; }
bool operator==(V2 a, V2 b) { return a.x == b.x && a.y == b.y; }
V2 c = V2{1, 2} + V2{10, 20};
```

vāṇी:

```vani
// No operator overloading: name the operation.
struct V2 { x: i64, y: i64 }
fn v2_add(a: V2, b: V2) -> V2 { return V2 { x: a.x + b.x, y: a.y + b.y }; }
fn v2_eq(a: V2, b: V2) -> bool { return a.x == b.x && a.y == b.y; }
fn main() -> i64 {
  let c: V2 = v2_add(V2 { x: 1, y: 2 }, V2 { x: 10, y: 20 });
  print c.x, c.y, v2_eq(c, V2 { x: 11, y: 22 });
  return 0;
}
```

```text
11 22 true
```

vāṇी has no operator overloading: `+` on a struct is a compile error, never a hidden function call. Write a named function. The cost is the same, since the C++ operator is a function call too.

### Templates

C++:

```cpp
template <typename T>
T max_of(T a, T b) { return a.cmp(b) >= 0 ? a : b; }
```

vāṇी:

```vani
// A template -> a generic with a bound; one copy is compiled per type.
interface Cmp { fn cmp(self: Self, other: Self) -> i64; }
struct Speed { mbps: i64 }
implement Cmp for Speed {
  fn cmp(self: Speed, other: Speed) -> i64 { return self.mbps - other.mbps; }
}
fn max_of<T>(a: T, b: T) -> T where T is Cmp {
  if a.cmp(b) >= 0 { return a; }
  return b;
}
fn main() -> i64 {
  let s: Speed = max_of(Speed { mbps: 12 }, Speed { mbps: 480 });
  print "fastest", s.mbps;
  return 0;
}
```

```text
fastest 480
```

A generic function with a bound. As with a C++ template, one copy is compiled for each type it is used with, so there is no run-time cost. The bound (`where T is Cmp`) names what the body needs, so a call with a type that doesn't implement `Cmp` is rejected at the call. A generic that is never called is not compiled at all, and the compiler warns about it. There is no specialization: write a separately named function for the special case ([4c](../intermediate/04c_generics_primer.md)).

### `#[derive(Debug, Clone, PartialEq)]`

Rust:

```rust
#[derive(Debug, Clone, Copy, PartialEq)]
struct Port { hub: i64, num: i64 }
println!("{:?}", p);
assert_eq!(a, b);
```

vāṇी:

```vani
// No derive macros: write the function once, by hand.
struct Port { hub: i64, num: i64 }
fn port_show(p: Port) { print "Port", p.hub, p.num; }
fn port_eq(a: Port, b: Port) -> bool { return a.hub == b.hub && a.num == b.num; }
fn main() -> i64 {
  let a: Port = Port { hub: 1, num: 3 };
  let b: Port = a;            // plain data copies; no Clone needed
  port_show(b);
  print port_eq(a, b);
  return 0;
}
```

```text
Port 1 3
true
```

vāṇी has no macros, so nothing is generated for you: write `show` and `eq` once by hand. A struct of plain values copies on assignment with no `Clone`. For a struct that owns memory, `clone(v)` does a deep copy.

### Destructors (RAII)

C++:

```cpp
struct Claim {
    int port;
    ~Claim() { std::printf("release port %d\n", port); }
};
{ Claim c{2}; /* ... */ }   // destructor runs here
```

vāṇी:

```vani
// A destructor -> implement Drop; it runs when the owner leaves scope.
struct Claim { port: i64 }
interface Drop { fn drop(self: mut ref Claim) -> i64; }
implement Drop for Claim {
  fn drop(self: mut ref Claim) -> i64 { print "release port", self.port; return 0; }
}
fn main() -> i64 {
  {
    let c: Claim = Claim { port: 2 };
    print "using port", c.port;
  }
  print "after the block";
  return 0;
}
```

```text
using port 2
release port 2
after the block
```

`implement Drop` gives a type a destructor that runs when its owner goes out of scope, as in C++. Owned memory (`Vec`, `OwnedStr`, `Box`) is freed automatically, with no `Drop` needed. Write one only for an extra action such as releasing a port or a lock.

### Multiple inheritance

C++:

```cpp
struct Named   { virtual const char* name() const = 0; };
struct Powered { virtual int power_ma() const = 0; };
struct Hub : Named, Powered { /* ... */ };
```

vāṇी:

```vani
// Multiple inheritance -> one type implements several interfaces.
interface Named { fn name(self: Self) -> Str; }
interface Powered { fn power_ma(self: Self) -> i64; }
struct Hub { ports: i64 }
implement Named for Hub { fn name(self: Hub) -> Str { return "hub"; } }
implement Powered for Hub { fn power_ma(self: Hub) -> i64 { return 100 * self.ports; } }
fn report<T>(d: T) where T is Named { print "device:", d.name(); }
fn main() -> i64 {
  let h: Hub = Hub { ports: 4 };
  report(h);
  print "draws", h.power_ma(), "mA";
  return 0;
}
```

```text
device: hub
draws 400 mA
```

A type implements as many interfaces as it needs. Each interface is separate, so the diamond problem can't arise. A generic function asks only for the interface it uses (`where T is Named`).

### `HashMap` / `std::unordered_map`

Rust:

```rust
let mut ports: HashMap<u64, u32> = HashMap::new();
ports.insert(4001, 1);
if let Some(old) = ports.insert(4001, 2) { println!("moved from {old}"); }
let p = ports.get(&4002).copied().unwrap_or(0);
ports.remove(&4002);
```

vāṇी:

```vani
// HashMap<K, V> is built in: insert, get (an Option), remove, len.
fn main() -> i64 {
  let ports: HashMap<i64, i64> = hashmap_new();   // device id -> port
  let _ = hashmap_insert(mut ref ports, 4001, 1);
  let _ = hashmap_insert(mut ref ports, 4002, 3);
  let old: Option<i64> = hashmap_insert(mut ref ports, 4001, 2);  // re-plugged
  match old { Option.Some(p) then { print "4001 moved from port", p; } Option.None then { } }
  print "4002 on port", option_unwrap_or(hashmap_get(ref ports, 4002), 0 - 1);
  let _ = hashmap_remove(mut ref ports, 4002);                     // unplugged
  print "4002 present:", hashmap_contains_key(ref ports, 4002);
  print "devices:", hashmap_len(ref ports);
  return 0;
}
```

```text
4001 moved from port 1
4002 on port 3
4002 present: false
devices: 1
```

`HashMap<K, V>` is built in, and the operations are plain functions: `hashmap_insert` returns the previous value as an `Option`, the same way Rust's `insert` does, and `hashmap_get` returns an `Option` too. A function that only reads the map takes `ref HashMap<K, V>`. `HashSet`, `BTreeMap` and `BTreeSet` work the same way.

### `Arc<Mutex<T>>` shared between threads

Rust:

```rust
let counts = Arc::new(Mutex::new(Counts { events: 0 }));
let c2 = Arc::clone(&counts);                 // atomic count = 2
let h = thread::spawn(move || { c2.lock().unwrap().events += 1; });
h.join().unwrap();
```

vāṇी:

```vani
// The owner keeps the Mutex; each task borrows it with `ref`.
struct Counts { events: i64 }

fn worker(m: ref Mutex<Counts>, n: i64) -> i64 {
  let i: i64 = 0;
  while i < n {
    let g: Guard<Counts> = mutex_lock(m);
    let c: Counts = guard_get(ref g);
    guard_set(mut ref g, Counts { events: c.events + 1 });
    i = i + 1;
  }                                  // each guard unlocks at the end of its iteration
  return n;
}

fn main() -> i64 {
  let m: Mutex<Counts> = mutex_new(Counts { events: 0 });
  let a: Task<i64> = task worker(ref m, 1000);
  let b: Task<i64> = task worker(ref m, 1000);
  let done: i64 = join a + join b;
  let g: Guard<Counts> = mutex_lock(ref m);
  print "workers did", done, "counted", guard_get(ref g).events;
  return 0;
}
```

```text
workers did 2000 counted 2000
```

There is no `Arc`. `main` owns the `Mutex`, and each task borrows it with `ref`. That is safe because the borrow can't outlive the owner: the tasks are joined before `main` returns. Rust needs `Arc` because a spawned thread may outlive the function that spawned it, so the count decides who frees the data. In vāṇी the owner frees it, and nothing increments an atomic count on every clone. The `Guard` unlocks when it goes out of scope, like Rust's `MutexGuard`.

### `Arc<AtomicI64>` for one shared counter

Rust:

```rust
let hits = Arc::new(AtomicI64::new(0));
let h2 = Arc::clone(&hits);
thread::spawn(move || { h2.fetch_add(1, Ordering::SeqCst); });
```

vāṇी:

```vani
// A single shared number needs no lock: an atomic, borrowed by each task.
fn worker(n: ref Atomic<i64>, k: i64) -> i64 {
  let i: i64 = 0;
  while i < k { let _ = atomic_fetch_add(n, 1); i = i + 1; }
  return 0;
}
fn main() -> i64 {
  let hits: Atomic<i64> = atomic_new(0);
  let a: Task<i64> = task worker(ref hits, 5000);
  let b: Task<i64> = task worker(ref hits, 5000);
  let _ = join a; let _ = join b;
  print "hits", atomic_load(ref hits);
  return 0;
}
```

```text
hits 10000
```

Same pattern without the lock: the owner keeps an `Atomic<i64>` and the tasks borrow it. `atomic_fetch_add` is a single atomic instruction, the same as Rust's `fetch_add`. See [3c, Pattern 5](../intermediate/03c_shared_ownership_primer.md) and the concurrency chapters for channels, which move ownership between tasks instead of sharing it.

### Raw pointers and `unsafe`

vāṇी has `Ptr<T>` and `PtrMut<T>` for memory-mapped hardware and
foreign code. They are for drivers and FFI, not for building data
structures. See [4a Embedded](04a_embedded_primer.md) and
[FFI](../intermediate/09_ffi.md). For everything else, the handles and
indices above do the same job and can be checked.

## What it costs: measurements

Each benchmark below makes 200 million calls or reads (20 million
allocations for the last pair), and the result feeds the next iteration
so the compiler can't skip the work. Every number is the best of 3 runs on an Intel Xeon
E3-1220 v3 (3.1 GHz), built with `vanic build` (LLVM) and with
`vanic emit-c` + `gcc -O2` (C).

| What | LLVM | C | Per operation |
|---|---|---|---|
| `enum` + `match` dispatch | 0.52 s | 0.50 s | ~2.5 ns |
| function-pointer dispatch (`Vec<fn(i64) -> i64>`) | 0.51 s | 0.49 s | ~2.5 ns |
| `dyn` interface dispatch (`Vec<dyn Op>`) | 0.59 s | 0.55 s | ~2.8 ns |
| raw index read `vals[k]` | 0.12 s | 0.12 s | ~0.6 ns |
| generation-checked handle read | 0.21 s | 0.23 s | ~1.1 ns |
| `Box<N>` per iteration, not escaping | 0.01 s | 0.01 s | allocation removed |
| arena (`Vec<N>` cleared and refilled) | 0.02 s | 0.02 s | ~1 ns |

What the numbers say:

- **Dispatch.** `enum`, function pointers and `dyn` cost about the same.
  The 10% for `dyn` is the extra load through the vtable. That is the
  same cost as a C++ virtual call, because it is the same machine code.
  Pick by design (closed set: `enum`; open set: `dyn`), not by speed.
- **Handles vs pointers.** A checked handle costs about 0.5 ns more per
  access than a bare index, in a loop that does nothing else. In real
  code (an event that prints, writes a register or talks to a device)
  that is noise. In return, the use-after-free and the reused-slot bug
  become a value you can test for.
- **Box.** When a `Box` never escapes its loop iteration, both compilers
  remove the `malloc`/`free` pair entirely. An arena is the tool for
  boxes that do escape: one allocation for many objects, freed together.
- **What you don't pay.** There is no reference-count increment or
  decrement on every copy (with `shared_ptr` that is an atomic operation),
  no weak-pointer control block, and no exception unwinding tables.

The one new cost this chapter adds is `Vec<dyn Iface>` ownership: one
`malloc` per element pushed and one `free` when the Vec is dropped. Store
the values in a `Vec` of the concrete type, or in an `enum`, when that
matters.

## Summary

- Instead of sharing a pointer, give one place ownership and hand out a
  borrow or a checked handle.
- Instead of a back-pointer, use an id that can be looked up and can go
  stale safely.
- Instead of modifying a list while you loop over it, collect the changes
  and apply them after the loop.
- Closed set of types: `enum` + `match`. Open set: `dyn`. Both run about
  as fast as C++.
