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
