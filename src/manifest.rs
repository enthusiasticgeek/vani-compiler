//! `vani.toml` manifest parser + `vani.lock` writer.
//!
//! Kosh pre-registry arc (2026-06-16):
//!   - `[package].version` — optional semver string
//!   - `[deps]` inline tables accept `path` + optional `version`
//!     constraint (`"^1.0"`, `"~1.2.3"`, `">=1.0, <2.0"`)
//!   - `write_lockfile` — writes `vani.lock` next to `vani.toml`
//!   - `lockfile_is_stale` — true when lock is absent or older
//!     than the manifest
//!   - `vendor_deps` — copies dep source trees to `vendor/`
//!
//! Registry-dependent steps (resolver, `vanic add`, `vanic publish`)
//! ship once the Kosh index repo is created.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Parsed `vani.toml` manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub package_name: String,
    /// Optional semver version string from `[package].version`.
    pub package_version: Option<String>,
    /// Absolute path to the entry `.vani` file.
    pub entry_path: PathBuf,
    /// Directory containing `vani.toml`.
    pub root_dir: PathBuf,
    /// Absolute path to `vani.toml` itself (for lockfile staleness).
    pub manifest_path: PathBuf,
    pub deps: Vec<Dependency>,
    /// Optional path to a CA certificate bundle for private registries.
    /// Set via `[registry]\ncafile = "/path/to/ca.pem"` in `vani.toml`.
    /// `VANI_HTTP_CAINFO` env var overrides this value.
    pub registry_cafile: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dependency {
    /// Name as written in `[deps]`.
    pub name: String,
    /// Absolute path to the dep's entry `.vani` source.
    pub entry_path: PathBuf,
    /// Root directory of the dep package.
    pub root_dir: PathBuf,
    /// Relative path string as written in the manifest (`{ path = "..." }`).
    pub path_rel: String,
    /// Optional version constraint from `{ version = "^1.0" }`.
    pub version_req: Option<String>,
    /// Version advertised by the dep's own `[package].version` (may be None).
    pub resolved_version: Option<String>,
}

#[derive(Debug)]
pub enum ManifestError {
    Io(String),
    Parse { line: usize, message: String },
    MissingField { section: String, key: String },
    UnknownSection(String),
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Io(m) => write!(f, "vani.toml: {}", m),
            ManifestError::Parse { line, message } => {
                write!(f, "vani.toml:{}: {}", line, message)
            }
            ManifestError::MissingField { section, key } => write!(
                f,
                "vani.toml: missing required `{}` in [{}] section",
                key, section
            ),
            ManifestError::UnknownSection(name) => {
                write!(f, "vani.toml: unknown section [{}]", name)
            }
        }
    }
}

/// Locate the nearest `vani.toml` by walking up from `start`
/// until either found or the filesystem root is reached.
/// Returns `None` if no manifest is found.
pub fn find_manifest(start: &Path) -> Option<PathBuf> {
    let mut cur: Option<&Path> = if start.is_file() {
        start.parent()
    } else {
        Some(start)
    };
    while let Some(dir) = cur {
        let candidate = dir.join("vani.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        cur = dir.parent();
    }
    None
}

pub fn load_manifest(manifest_path: &Path) -> Result<Manifest, ManifestError> {
    let mut visiting: HashSet<PathBuf> = HashSet::new();
    load_manifest_impl(manifest_path, &mut visiting)
}

/// `load_manifest` recurses into each `[deps]` entry's own `vani.toml`
/// purely to read its `entry_path`/`root_dir`/`package_version` (the
/// full transitive-dep graph is `resolve_transitive_deps`'s job, run
/// separately). That recursion had no cycle guard at all until the
/// Kosh namespacing arc's Phase 2 (2026-07-21, see
/// `docs/kosh_namespacing_design.md`) -- a genuine circular `[deps]`
/// reference (`pkg_a` depends on `pkg_b` depends on `pkg_a`) recursed
/// unboundedly and crashed/hung *before* `check_dependency_cycles` ever
/// got a chance to run, since every path that loads a manifest funnels
/// through here. `visiting` tracks the current DFS path (canonical
/// manifest paths, pushed before recursing into a dep, popped after a
/// successful load) so a cycle is rejected cleanly instead of blowing
/// the stack; a legitimate diamond (two deps sharing a third) is
/// unaffected since the same manifest can be visited on two different,
/// non-overlapping DFS paths.
fn load_manifest_impl(
    manifest_path: &Path,
    visiting: &mut HashSet<PathBuf>,
) -> Result<Manifest, ManifestError> {
    let canonical = std::fs::canonicalize(manifest_path)
        .unwrap_or_else(|_| manifest_path.to_path_buf());
    if !visiting.insert(canonical.clone()) {
        return Err(ManifestError::Io(format!(
            "circular [deps] reference detected while loading '{}' -- a \
             package's own dependency chain points back to itself",
            manifest_path.display()
        )));
    }

    let source = std::fs::read_to_string(manifest_path).map_err(|e| {
        ManifestError::Io(format!("read '{}': {}", manifest_path.display(), e))
    })?;
    let (sections, dep_entries) = parse_toml_minimal(&source)?;
    let pkg = sections.get("package").ok_or(ManifestError::MissingField {
        section: "package".into(),
        key: "package".into(),
    })?;
    let name = pkg
        .get("name")
        .ok_or_else(|| ManifestError::MissingField {
            section: "package".into(),
            key: "name".into(),
        })?
        .clone();
    let entry_rel = pkg
        .get("entry")
        .ok_or_else(|| ManifestError::MissingField {
            section: "package".into(),
            key: "entry".into(),
        })?
        .clone();
    let package_version = pkg.get("version").cloned();
    let root_dir = manifest_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let entry_path = root_dir.join(entry_rel);
    let mut deps: Vec<Dependency> = Vec::new();
    for (dep_name, dep_path_rel, version_req) in &dep_entries {
        let dep_dir = root_dir.join(dep_path_rel);
        let dep_manifest_path = dep_dir.join("vani.toml");
        let dep_loaded = load_manifest_impl(&dep_manifest_path, visiting).map_err(|e| {
            ManifestError::Io(format!(
                "loading dep '{}' from '{}': {}",
                dep_name, dep_manifest_path.display(), e
            ))
        })?;
        deps.push(Dependency {
            name: dep_name.clone(),
            entry_path: dep_loaded.entry_path,
            root_dir: dep_loaded.root_dir,
            path_rel: dep_path_rel.clone(),
            version_req: version_req.clone(),
            resolved_version: dep_loaded.package_version,
        });
    }
    let registry_cafile = sections
        .get("registry")
        .and_then(|s| s.get("cafile"))
        .cloned();
    visiting.remove(&canonical);
    Ok(Manifest {
        package_name: name,
        package_version,
        entry_path,
        root_dir,
        manifest_path: manifest_path.to_path_buf(),
        deps,
        registry_cafile,
    })
}

/// Kosh namespacing arc, Phase 1 (2026-07-21, see
/// `docs/kosh_namespacing_design.md`): recursively walk `manifest`'s
/// `[deps]` -- and each dependency's own `[deps]`, transitively -- and
/// return the flattened, deduplicated set of every package reachable
/// from it, in name order (deterministic).
///
/// This is what fixes the "diamond dependency" bug: `load_manifest`
/// already recurses into each dep's own `vani.toml` (to validate it
/// exists and read its entry path), but silently discarded that dep's
/// OWN `deps` -- so a transitive dependency (a dependency of a
/// dependency) was only ever included if the immediate dependency's
/// source happened to still have an explicit `use "../vendor/X/..."`
/// line reaching it. Two dependents that each vendor their own copy of
/// the same transitive package (e.g. two path-deps both depending on
/// `matrix`) previously produced silently-missing functions instead of
/// resolving to one shared package.
///
/// Identity for dedup purposes is `(name, resolved_version)` -- not
/// file path, since a diamond-shared package legitimately lives at two
/// different vendored paths on disk (`vendor/a/vendor/matrix` vs
/// `vendor/b/vendor/matrix`) but must resolve to one compiled copy.
/// Two different versions of the same package name reachable from the
/// same graph is a hard error in v1 -- vāṇी requires a single resolved
/// version per package name across the whole dependency graph (no
/// per-edge version resolution the way Cargo does; not needed at the
/// current ecosystem scale, and a real gap if it ever is).
///
/// Cycle safety: a `visiting` set tracks the current DFS path (pushed
/// before recursing into a dep, popped after) so `A` depending on `B`
/// depending on `A` cannot loop forever. This is a safety net, not a
/// diagnostic -- Phase 2 (Tarjan SCC over the package graph, mirroring
/// `vanic acyclicity`'s function-call-graph analysis) is what gives a
/// full cycle-chain error message. For now a cycle just errors plainly.
pub fn resolve_transitive_deps(manifest: &Manifest) -> Result<Vec<Dependency>, String> {
    if let Some(err) = cycle_error(&manifest.package_name, &manifest.manifest_path) {
        return Err(err);
    }

    let mut resolved: HashMap<String, Dependency> = HashMap::new();
    let mut visiting: HashSet<PathBuf> = HashSet::new();
    let root_canonical = std::fs::canonicalize(&manifest.manifest_path)
        .unwrap_or_else(|_| manifest.manifest_path.clone());
    visiting.insert(root_canonical);
    resolve_transitive_deps_inner(manifest, &mut resolved, &mut visiting)?;
    let mut out: Vec<Dependency> = resolved.into_values().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Kosh namespacing arc, Phase 2 (2026-07-21, see
/// `docs/kosh_namespacing_design.md`): package-level circular-
/// dependency detection. Reuses the exact Tarjan SCC algorithm that
/// backs `vanic acyclicity`'s function-call-graph analysis
/// (`crate::acyclicity::tarjan_scc` -- already generic over any
/// `HashMap<String, Vec<String>>` adjacency, no changes needed to
/// reuse it here) against the *package* dependency graph instead.
///
/// Builds the full graph reachable from `(root_name, root_manifest_path)`
/// -- the root project + every package reachable through `[deps]`,
/// identified by name -- and returns every cycle found, each as its
/// members in sorted order. An empty result means the graph is acyclic.
/// Unlike `resolve_transitive_deps_inner`'s DFS `visiting` guard (a
/// plain safety net that only detects the first cycle it happens to
/// walk into and stops), this walks the entire graph up front and
/// reports every cycle that exists.
///
/// Takes a bare `(name, path)` pair rather than an already-loaded
/// `Manifest` deliberately: `load_manifest` recurses into every
/// dependency's manifest just to resolve entry paths (see
/// `load_manifest_impl`'s doc comment), which means it fails
/// (correctly, via its own cycle guard) on exactly the input this
/// function exists to analyze -- if this took a `&Manifest`, callers
/// would need to have already called the very function that breaks on
/// cyclic input. Building the graph shape only needs each manifest's
/// raw `[deps]` (name, relative-path) pairs, which `parse_toml_minimal`
/// gives directly with no recursion at all -- so cycle-safety here
/// comes purely from `loaded` (each manifest file visited at most once
/// while building the graph; Tarjan SCC below is what actually finds
/// the cycles in it).
pub fn check_dependency_cycles(root_name: &str, root_manifest_path: &Path) -> Vec<Vec<String>> {
    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    let mut node_order: Vec<String> = Vec::new();
    let mut queue: Vec<(String, PathBuf)> =
        vec![(root_name.to_string(), root_manifest_path.to_path_buf())];
    let mut loaded: HashSet<PathBuf> = HashSet::new();

    while let Some((name, manifest_path)) = queue.pop() {
        let canonical = std::fs::canonicalize(&manifest_path)
            .unwrap_or_else(|_| manifest_path.clone());
        if !loaded.insert(canonical) {
            continue;
        }
        node_order.push(name.clone());
        let edges = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|source| parse_toml_minimal(&source).ok())
            .map(|(_, dep_entries)| {
                let root_dir = manifest_path
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("."));
                let mut edges = Vec::new();
                for (dep_name, dep_path_rel, _version_req) in &dep_entries {
                    edges.push(dep_name.clone());
                    queue.push((
                        dep_name.clone(),
                        root_dir.join(dep_path_rel).join("vani.toml"),
                    ));
                }
                edges
            })
            .unwrap_or_default();
        graph.insert(name, edges);
    }

    let sccs = crate::acyclicity::tarjan_scc(&node_order, &graph);
    let mut cycles: Vec<Vec<String>> = Vec::new();
    for scc in sccs {
        if scc.len() > 1 {
            let mut members = scc;
            members.sort();
            cycles.push(members);
        } else if scc.len() == 1 {
            let n = &scc[0];
            if graph.get(n).map(|e| e.contains(n)).unwrap_or(false) {
                cycles.push(scc);
            }
        }
    }
    cycles.sort();
    cycles
}

fn format_dependency_cycle(cycle: &[String]) -> String {
    if cycle.len() == 1 {
        format!("'{}' depends on itself", cycle[0])
    } else {
        let mut chain = cycle.join(" -> ");
        chain.push_str(&format!(" -> {}", cycle[0]));
        chain
    }
}

/// Runs `check_dependency_cycles` and formats a ready-to-return `Err`
/// string if any cycle was found, or `None` if the graph is acyclic.
fn cycle_error(root_name: &str, root_manifest_path: &Path) -> Option<String> {
    let cycles = check_dependency_cycles(root_name, root_manifest_path);
    if cycles.is_empty() {
        return None;
    }
    let mut msg = String::from("circular dependency detected in the Kosh dependency graph:\n");
    for c in &cycles {
        msg.push_str(&format!("  {}\n", format_dependency_cycle(c)));
    }
    msg.push_str(
        "\nvāṇी does not support circular package dependencies. Break \
         the cycle by removing one of the [deps] edges shown above.",
    );
    Some(msg)
}

/// Cheap, non-recursive read of just `[package].name` from a
/// `vani.toml`, via the same non-recursive `parse_toml_minimal` used
/// by `check_dependency_cycles`. Used to check for cycles *before*
/// attempting `load_manifest` on the root manifest -- `load_manifest`
/// recurses into every `[deps]` entry's own manifest just to resolve
/// entry paths, so on a genuinely cyclic root project it fails (via
/// `load_manifest_impl`'s cycle guard) before ever returning a
/// `Manifest` to check cycles against. Falls back to `"<root>"` if the
/// name can't be read for any reason (malformed manifest, etc.) --
/// `load_manifest` will report that failure properly on its own right
/// after this check passes; this function only needs *a* stable label
/// for the graph's entry node, not a fully validated one.
fn read_package_name(manifest_path: &Path) -> String {
    std::fs::read_to_string(manifest_path)
        .ok()
        .and_then(|source| parse_toml_minimal(&source).ok())
        .and_then(|(sections, _)| sections.get("package")?.get("name").cloned())
        .unwrap_or_else(|| "<root>".to_string())
}

/// Kosh namespacing arc, Phase 2: check for a circular `[deps]` graph
/// starting from `manifest_path`, without requiring a successfully
/// `load_manifest`-ed `Manifest` first (see `read_package_name`'s doc
/// comment for why that ordering matters). Call this before
/// `load_manifest` on any manifest reached from a fresh entry point;
/// `resolve_transitive_deps` already does the equivalent check
/// internally once it has a `Manifest` in hand for the *rest* of the
/// graph, but the root manifest's own `load_manifest` call is exactly
/// the one call site that must be guarded before it happens, not after.
pub fn check_cycles_before_load(manifest_path: &Path) -> Option<String> {
    let root_name = read_package_name(manifest_path);
    cycle_error(&root_name, manifest_path)
}

fn resolve_transitive_deps_inner(
    manifest: &Manifest,
    resolved: &mut HashMap<String, Dependency>,
    visiting: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    for dep in &manifest.deps {
        if let Some(existing) = resolved.get(&dep.name) {
            if existing.resolved_version != dep.resolved_version {
                return Err(format!(
                    "dependency version conflict: '{}' is required as {} via one \
                     path and {} via another -- vāṇी requires a single resolved \
                     version per package name across the whole dependency graph. \
                     Align the version requirements in the affected vani.toml files.",
                    dep.name,
                    existing
                        .resolved_version
                        .as_deref()
                        .unwrap_or("<unversioned>"),
                    dep.resolved_version.as_deref().unwrap_or("<unversioned>"),
                ));
            }
            // Diamond case: already fully resolved via another path.
            continue;
        }

        let dep_manifest_path = dep.root_dir.join("vani.toml");
        let canonical = std::fs::canonicalize(&dep_manifest_path)
            .unwrap_or_else(|_| dep_manifest_path.clone());
        if !visiting.insert(canonical.clone()) {
            return Err(format!(
                "circular dependency detected: '{}' is reachable from itself \
                 through its own dependency graph",
                dep.name
            ));
        }

        resolved.insert(dep.name.clone(), dep.clone());

        if dep_manifest_path.is_file() {
            let dep_manifest = load_manifest(&dep_manifest_path).map_err(|e| {
                format!(
                    "loading transitive deps of '{}' from '{}': {}",
                    dep.name,
                    dep_manifest_path.display(),
                    e
                )
            })?;
            resolve_transitive_deps_inner(&dep_manifest, resolved, visiting)?;
        }

        visiting.remove(&canonical);
    }
    Ok(())
}

/// Returns true when `vani.lock` is absent or older than `vani.toml`.
pub fn lockfile_is_stale(manifest_path: &Path) -> bool {
    let lock_path = manifest_path.with_file_name("vani.lock");
    if !lock_path.exists() {
        return true;
    }
    let mf_mtime = std::fs::metadata(manifest_path)
        .and_then(|m| m.modified())
        .ok();
    let lk_mtime = std::fs::metadata(&lock_path)
        .and_then(|m| m.modified())
        .ok();
    match (mf_mtime, lk_mtime) {
        (Some(mf), Some(lk)) => mf > lk,
        _ => true,
    }
}

/// Write (or overwrite) `vani.lock` next to `vani.toml`.
///
/// Format mirrors Cargo.lock enough that the same tooling habits
/// apply, but uses `vani.lock` as the filename.
/// Kosh namespacing arc, Phase 4 (2026-07-21, see
/// `docs/kosh_namespacing_design.md`): records the FULL resolved
/// transitive dependency graph (`resolve_transitive_deps`), not just
/// direct `[deps]` entries. Before this, a transitive dependency (a
/// dependency of a dependency) had no record in `vani.lock` at all --
/// consistent with `compile_path` itself only walking one level deep
/// before NS-1 fixed that gap.
///
/// `vani.lock` today is write-only (verified: nothing in the codebase
/// ever parses it back, `lockfile_is_stale` only checks its mtime) --
/// it exists as a human/CI-facing record of what's actually resolved,
/// not yet as an input to compilation. So this only needs to be an
/// accurate snapshot, not round-trip-parseable back into a `Manifest`.
///
/// Direct deps (present in `manifest.deps`) keep the existing
/// `path`/`version-req` fields, since those are meaningful relative to
/// the root project. Transitive-only deps (reached through another
/// package's own `[deps]`) instead record an absolute `root-path` --
/// there's no single well-defined "path relative to root" for a
/// package that might be vendored at different nesting depths by
/// different dependents in the same graph. Both kinds get a `direct`
/// bool so a reader can tell them apart at a glance.
pub fn write_lockfile(manifest: &Manifest) -> Result<(), String> {
    let lock_path = manifest.manifest_path.with_file_name("vani.lock");
    let mut out = String::new();
    out.push_str("# This file is @generated by vanic.\n");
    out.push_str("# It is not intended for manual editing.\n");
    out.push_str("version = 1\n");

    // Root package entry.
    out.push_str("\n[[package]]\n");
    out.push_str(&format!("name = \"{}\"\n", manifest.package_name));
    if let Some(v) = &manifest.package_version {
        out.push_str(&format!("version = \"{}\"\n", v));
    } else {
        out.push_str("version = \"0.0.0\"\n");
    }

    let direct_names: HashSet<String> =
        manifest.deps.iter().map(|d| d.name.clone()).collect();
    let all_deps = resolve_transitive_deps(manifest)?;

    for dep in &all_deps {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = \"{}\"\n", dep.name));
        if let Some(v) = &dep.resolved_version {
            out.push_str(&format!("version = \"{}\"\n", v));
        } else {
            out.push_str("version = \"0.0.0\"\n");
        }
        out.push_str("source = \"local\"\n");
        let is_direct = direct_names.contains(&dep.name);
        out.push_str(&format!("direct = {}\n", is_direct));
        if is_direct {
            out.push_str(&format!("path = \"{}\"\n", dep.path_rel));
            if let Some(req) = &dep.version_req {
                out.push_str(&format!("version-req = \"{}\"\n", req));
            }
        } else {
            let root_path = std::fs::canonicalize(&dep.root_dir)
                .unwrap_or_else(|_| dep.root_dir.clone());
            out.push_str(&format!("root-path = \"{}\"\n", root_path.display()));
        }
    }

    std::fs::write(&lock_path, &out)
        .map_err(|e| format!("failed to write vani.lock: {}", e))
}

/// Copy each dep's source tree into `vendor/<dep-name>/` under
/// the manifest's root directory. Returns a list of (name, dest)
/// pairs for each dep that was vendored.
///
/// Skips copying if the dep's root_dir is already inside `vendor/`
/// (idempotent re-vendor).
pub fn vendor_deps(manifest: &Manifest) -> Result<Vec<(String, PathBuf)>, String> {
    let vendor_dir = manifest.root_dir.join("vendor");
    std::fs::create_dir_all(&vendor_dir)
        .map_err(|e| format!("failed to create vendor/: {}", e))?;

    let mut vendored: Vec<(String, PathBuf)> = Vec::new();
    for dep in &manifest.deps {
        let dest = vendor_dir.join(&dep.name);
        // Skip if the dep is already inside vendor/ (idempotent).
        if dep.root_dir.starts_with(&vendor_dir) {
            vendored.push((dep.name.clone(), dest));
            continue;
        }
        copy_dir_vani(&dep.root_dir, &dest)
            .map_err(|e| format!("vendoring '{}': {}", dep.name, e))?;
        vendored.push((dep.name.clone(), dest));
    }
    Ok(vendored)
}

/// Recursively copy `*.vani` files, `vani.toml`, and native FFI shim
/// SOURCE files (`.c`/`.h`/`.cu`/`.cuh`/`.cpp`/`.hpp`) from `src` to
/// `dst`.
///
/// The native-source extensions were added 2026-08-20 when the first
/// FFI-based Kosh package (`vani-cuda`) needed to ship a C/CUDA shim
/// file alongside its `.vani` bindings -- before this, `vanic publish`
/// silently dropped anything that wasn't `*.vani`/`vani.toml` from the
/// tarball, which would have made an FFI-based package fundamentally
/// unshippable (a consumer's `vanic add` would extract a vendor/ dir
/// with the `extern "C" fn` declarations but no shim to `--link-with`
/// against). `.cpp`/`.hpp` were added the same day for `vani-tensorrt`:
/// TensorRT's C++-object-shaped SDK headers make a plain-C shim
/// impossible (unlike CUDA/HIP's C-callable Runtime APIs), but
/// `--link-with some.cpp -lstdc++` was confirmed to already work
/// through vāṇी's existing `$CC`-based pipeline with no compiler
/// changes needed (gcc/clang auto-select the C++ front end by
/// extension) -- only the tarball's file filter needed extending.
/// Deliberately source-only, NOT `.o`/`.a`: those are platform/arch-
/// specific compiled artifacts (and for CUDA/HIP, GPU-architecture-
/// specific), so shipping one binary blob wouldn't work across
/// consumers' hardware -- shipping source and letting each consumer's
/// own `vanic build --link-with` compile it locally (via `cc`/`nvcc`/
/// `hipcc`) is the only approach that works generally, matching the
/// existing `09_ffi.md` UART/file-I/O shim pattern where the shim's
/// `.c` file already sits alongside the `.vani` source.
fn copy_dir_vani(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("create '{}': {}", dst.display(), e))?;
    let entries = std::fs::read_dir(src)
        .map_err(|e| format!("read dir '{}': {}", src.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            // Skip hidden dirs and build output. `vendor/` is deliberately
            // NOT skipped: both `vanic vendor` and `vanic publish`'s tarball
            // builder need to carry a path-dependency's already-vendored
            // source along with it so multi-level dependencies (and
            // published packages that depend on other packages) are
            // self-contained. `vanic add`/`vanic vendor` only ever populate
            // vendor/ via tar extraction or a plain directory copy -- never
            // symlinks -- so there is no cycle risk in practice.
            if name_str.starts_with('.') || name_str == "target" {
                continue;
            }
            copy_dir_vani(&path, &dst.join(&name))?;
        } else if name_str.ends_with(".vani")
            || name_str == "vani.toml"
            || name_str.ends_with(".c")
            || name_str.ends_with(".h")
            || name_str.ends_with(".cu")
            || name_str.ends_with(".cuh")
            || name_str.ends_with(".cpp")
            || name_str.ends_with(".hpp")
        {
            let dest_file = dst.join(&name);
            std::fs::copy(&path, &dest_file)
                .map_err(|e| format!("copy '{}' -> '{}': {}", path.display(), dest_file.display(), e))?;
        }
    }
    Ok(())
}

// ── Kosh registry: fetch, semver resolution, vanic add ──────────────────────

/// Sparse-index URL for the default Kosh registry.
pub const DEFAULT_REGISTRY: &str = "https://enthusiasticgeek.github.io/kosh-index";

/// Download URL template for the default registry.
/// `{name}` and `{version}` are substituted at download time.
/// Used as a fallback when `config.json` cannot be fetched or has no `dl` field.
pub const DEFAULT_DL_TEMPLATE: &str =
    "https://github.com/enthusiasticgeek/kosh-index/releases/download/{name}-v{version}/{name}-{version}.tar.gz";

// ── CA certificate thread-local ──────────────────────────────────────────────
//
// Registry operations set this at the start of each public fn so that
// every `curl` call in the call tree picks up the right cafile without
// threading an extra parameter through every helper.
//
// Priority (highest first):
//   1. `VANI_HTTP_CAINFO` environment variable
//   2. `[registry] cafile` in the project's `vani.toml`
//   3. Nothing — curl uses the OS cert store (correct for the public registry)

thread_local! {
    static CAFILE: std::cell::RefCell<Option<String>> =
        std::cell::RefCell::new(None);
}

/// Set the per-operation cafile (from `vani.toml`'s `[registry] cafile`).
/// Called once at the start of each public registry operation.
fn set_cafile(cafile: Option<String>) {
    CAFILE.with(|c| *c.borrow_mut() = cafile);
}

/// Return the effective CA bundle path: env var beats manifest cafile.
fn get_cafile() -> Option<String> {
    if let Ok(v) = std::env::var("VANI_HTTP_CAINFO") {
        if !v.is_empty() {
            return Some(v);
        }
    }
    CAFILE.with(|c| c.borrow().clone())
}

// ── Registry config.json fetch ───────────────────────────────────────────────

/// Fetch `{registry}/config.json` and return the `dl` URL template.
/// Falls back to `DEFAULT_DL_TEMPLATE` if the fetch fails or `dl` is absent.
///
/// Calling this at the start of `vanic add` / `vanic update` means a single
/// edit to `config.json` in the kosh-index repo updates all clients without a
/// compiler release — the pre-condition for a seamless CDN migration.
fn fetch_registry_dl_template(registry: &str) -> String {
    let url = format!("{}/config.json", registry.trim_end_matches('/'));
    if let Ok(text) = http_get_text(&url) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(dl) = v["dl"].as_str() {
                if !dl.is_empty() {
                    return dl.to_string();
                }
            }
        }
    }
    DEFAULT_DL_TEMPLATE.to_string()
}

/// A single version entry from the Kosh sparse index (`index/<name>.json`).
#[derive(Debug, Clone)]
pub struct RegistryEntry {
    pub name: String,
    pub version: String,
    pub cksum: String,
    pub yanked: bool,
}

/// Return value from `registry_add`.
pub struct AddResult {
    pub name: String,
    pub version: String,
    pub vendor_path: PathBuf,
}

/// Parse "X.Y.Z" → `(major, minor, patch)`. Strips pre-release suffixes.
fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().split('-').next().unwrap_or(s.trim());
    let mut it = s.split('.');
    let major: u64 = it.next()?.parse().ok()?;
    let minor: u64 = it.next()?.parse().ok()?;
    let patch: u64 = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// True if `ver` satisfies `constraint`.
/// Supported prefixes: `^`, `~`, `>=`, `>`, `=`, none (exact), `*`.
fn version_satisfies(ver: (u64, u64, u64), constraint: &str) -> bool {
    let c = constraint.trim();
    if c.is_empty() || c == "*" {
        return true;
    }
    if let Some(rest) = c.strip_prefix('^') {
        return parse_version(rest).map_or(false, |req| {
            if req.0 > 0 {
                ver.0 == req.0 && ver >= req
            } else if req.1 > 0 {
                ver.0 == 0 && ver.1 == req.1 && ver >= req
            } else {
                ver == req
            }
        });
    }
    if let Some(rest) = c.strip_prefix('~') {
        return parse_version(rest)
            .map_or(false, |req| ver.0 == req.0 && ver.1 == req.1 && ver >= req);
    }
    if let Some(rest) = c.strip_prefix(">=") {
        return parse_version(rest.trim()).map_or(false, |req| ver >= req);
    }
    if let Some(rest) = c.strip_prefix('>') {
        return parse_version(rest.trim()).map_or(false, |req| ver > req);
    }
    if let Some(rest) = c.strip_prefix('=') {
        return parse_version(rest.trim()).map_or(false, |req| ver == req);
    }
    parse_version(c).map_or(false, |req| ver == req)
}

/// Fetch the raw text body of a URL via `curl`.
/// Passes `--cacert <path>` when a CA file is configured (see `get_cafile`).
fn http_get_text(url: &str) -> Result<String, String> {
    let mut cmd = std::process::Command::new("curl");
    if let Some(ca) = get_cafile() {
        cmd.args(["--cacert", &ca]);
    }
    let out = cmd
        .args(["-fsSL", url])
        .output()
        .map_err(|e| format!("curl not found: {e}. Install curl to use registry features."))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("curl failed for '{}': {}", url, msg.trim()));
    }
    String::from_utf8(out.stdout)
        .map_err(|e| format!("registry response is not valid UTF-8: {e}"))
}

/// Download a URL to `dest` via `curl`.
/// Passes `--cacert <path>` when a CA file is configured (see `get_cafile`).
fn http_get_file(url: &str, dest: &Path) -> Result<(), String> {
    let mut cmd = std::process::Command::new("curl");
    if let Some(ca) = get_cafile() {
        cmd.args(["--cacert", &ca]);
    }
    let st = cmd
        .args(["-fsSL", "--output", &dest.to_string_lossy().into_owned(), url])
        .status()
        .map_err(|e| format!("curl not found: {e}"))?;
    if !st.success() {
        return Err(format!("curl failed downloading '{url}'"));
    }
    Ok(())
}

/// Extract `tarball.tar.gz` into `dest_dir`, stripping the top-level
/// path component (`tar --strip-components=1`).
fn extract_tar_gz(tarball: &Path, dest_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("create '{}': {e}", dest_dir.display()))?;
    let st = std::process::Command::new("tar")
        .args([
            "-xzf",
            &tarball.to_string_lossy().into_owned(),
            "-C",
            &dest_dir.to_string_lossy().into_owned(),
            "--strip-components=1",
        ])
        .status()
        .map_err(|e| format!("tar not found: {e}. Install tar to use registry features."))?;
    if !st.success() {
        return Err(format!("tar extraction failed for '{}'", tarball.display()));
    }
    Ok(())
}

/// Query the Kosh sparse index for the highest version of `name`
/// that satisfies `constraint` (or the latest if `None`).
pub fn fetch_best_version(
    registry: &str,
    name: &str,
    constraint: Option<&str>,
) -> Result<RegistryEntry, String> {
    let url = format!("{}/index/{}.json", registry.trim_end_matches('/'), name);
    let body = http_get_text(&url)?;
    let mut best: Option<((u64, u64, u64), RegistryEntry)> = None;
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_str(line).map_err(|e| format!("registry: bad JSON line: {e}"))?;
        if v["yanked"].as_bool().unwrap_or(false) {
            continue;
        }
        let ver_str = v["version"].as_str().unwrap_or("").to_string();
        let cksum = v["cksum"].as_str().unwrap_or("").to_string();
        let entry_name = v["name"].as_str().unwrap_or(name).to_string();
        if let Some(ver) = parse_version(&ver_str) {
            let ok = constraint.map_or(true, |c| version_satisfies(ver, c));
            if ok && best.as_ref().map_or(true, |(bv, _)| ver > *bv) {
                best = Some((
                    ver,
                    RegistryEntry { name: entry_name, version: ver_str, cksum, yanked: false },
                ));
            }
        }
    }
    best.map(|(_, e)| e).ok_or_else(|| match constraint {
        Some(c) => format!("no version of '{name}' satisfies '{c}'"),
        None => format!("no versions of '{name}' found in registry"),
    })
}

/// Add or update a `[deps]` entry in `vani.toml`.
///
/// - Updates the existing line if the dep name is already present.
/// - Appends to the `[deps]` section if it exists but doesn't have the dep.
/// - Appends a new `[deps]` section if one doesn't exist yet.
pub fn add_dep_to_manifest(
    manifest_path: &Path,
    name: &str,
    path_rel: &str,
    version_req: Option<&str>,
) -> Result<(), String> {
    let existing = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("read '{}': {e}", manifest_path.display()))?;

    let dep_line = match version_req {
        Some(req) => format!(r#"{name} = {{ path = "{path_rel}", version = "{req}" }}"#),
        None => format!(r#"{name} = {{ path = "{path_rel}" }}"#),
    };

    let mut out: Vec<String> = Vec::new();
    let mut in_deps = false;
    let mut dep_found = false;
    let mut deps_end_pos: Option<usize> = None;

    for raw in existing.lines() {
        let t = raw.trim();
        if t == "[deps]" {
            in_deps = true;
            out.push(raw.to_string());
            continue;
        }
        if t.starts_with('[') {
            if in_deps && deps_end_pos.is_none() {
                deps_end_pos = Some(out.len());
            }
            in_deps = false;
        }
        if in_deps && !dep_found {
            let key = t.split('=').next().unwrap_or("").trim();
            if key == name {
                out.push(dep_line.clone());
                dep_found = true;
                continue;
            }
        }
        out.push(raw.to_string());
    }

    if !dep_found {
        if in_deps {
            out.push(dep_line);
        } else if let Some(pos) = deps_end_pos {
            out.insert(pos, dep_line);
        } else {
            if out.last().map_or(false, |l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            out.push("[deps]".to_string());
            out.push(dep_line);
        }
    }

    let mut content = out.join("\n");
    if !content.ends_with('\n') {
        content.push('\n');
    }
    std::fs::write(manifest_path, content)
        .map_err(|e| format!("write '{}': {e}", manifest_path.display()))
}

/// Full `vanic add` operation: fetch best version, download + extract
/// tarball to `vendor/<name>/`, update `vani.toml`, rewrite `vani.lock`.
/// See the doc comment at `registry_add`'s call site. Non-identifier
/// characters (most commonly `-`) become `_`; a leading digit gets a
/// `_` prefix. Mirrors `lib.rs`'s `is_valid_vani_identifier` check
/// (kept as a separate small helper rather than shared across the
/// module boundary -- both are self-contained one-purpose checks).
fn sanitize_dep_key(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if out.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true) {
        out.insert(0, '_');
    }
    out
}

pub fn registry_add<F: Fn(&str)>(
    manifest_path: &Path,
    pkg_name: &str,
    version_constraint: Option<&str>,
    on_status: F,
) -> Result<AddResult, String> {
    // Set cafile from manifest so all HTTP calls in this operation use it.
    if let Ok(m) = load_manifest(manifest_path) {
        set_cafile(m.registry_cafile);
    }

    on_status(&format!("  fetching {pkg_name} from registry..."));
    let dl_template = fetch_registry_dl_template(DEFAULT_REGISTRY);
    let entry = fetch_best_version(DEFAULT_REGISTRY, pkg_name, version_constraint)?;
    on_status(&format!("  resolved {} v{}", entry.name, entry.version));

    let dl_url = dl_template
        .replace("{name}", &entry.name)
        .replace("{version}", &entry.version);

    let tmp_dir =
        std::env::temp_dir().join(format!("vanic-add-{}-{}", entry.name, entry.version));
    let tarball = tmp_dir.join(format!("{}-{}.tar.gz", entry.name, entry.version));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("temp dir: {e}"))?;

    on_status(&format!("  downloading {dl_url}..."));
    http_get_file(&dl_url, &tarball)?;

    on_status("  verifying checksum...");
    let dl_cksum = sha256_file(&tarball)?;
    if dl_cksum != entry.cksum {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(format!(
            "checksum mismatch for '{}' v{}: expected {} got {}",
            entry.name, entry.version, entry.cksum, dl_cksum
        ));
    }

    let root_dir = manifest_path.parent().unwrap_or(Path::new("."));
    let vendor_dest = root_dir.join("vendor").join(&entry.name);
    on_status(&format!("  extracting to {}...", vendor_dest.display()));
    extract_tar_gz(&tarball, &vendor_dest)?;

    let constraint_str = version_constraint
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("^{}", entry.version));
    let path_rel = format!("./vendor/{}", entry.name);

    // Kosh namespacing arc, Phase 5 (2026-07-21): a `[deps]` key
    // becomes a literal `module <key> { ... }` identifier (Phase 3,
    // `docs/kosh_namespacing_design.md`), but registry package names
    // aren't required to be valid vāṇी identifiers -- e.g. the real
    // published `hello-kosh` package. Writing the raw registry name as
    // the deps key by default would generate a `vani.toml` that fails
    // to compile out of the box. Sanitize it; the vendored directory
    // and registry lookups still use the real, unsanitized name --
    // only the `[deps]` table key (and therefore the namespace callers
    // use, `<key>::item`) changes.
    let dep_key = sanitize_dep_key(&entry.name);
    if dep_key != entry.name {
        on_status(&format!(
            "  note: '{}' isn't a valid vāṇी identifier, so it's added to \
             [deps] as `{}` (call its functions as `{}::item`)",
            entry.name, dep_key, dep_key
        ));
    }
    add_dep_to_manifest(manifest_path, &dep_key, &path_rel, Some(&constraint_str))?;

    let updated = load_manifest(manifest_path).map_err(|e| e.to_string())?;
    write_lockfile(&updated).map_err(|e| e.to_string())?;

    let _ = std::fs::remove_dir_all(&tmp_dir);

    Ok(AddResult { name: entry.name, version: entry.version, vendor_path: vendor_dest })
}

// ── Kosh publish ─────────────────────────────────────────────────────────────

/// Result returned by `publish_package`.
pub struct PublishResult {
    pub name: String,
    pub version: String,
    pub cksum: String,
    pub release_url: String,
}

/// Standard base64 encoding (RFC 4648, with `=` padding).
fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let n = match c.len() {
            1 => (c[0] as u32) << 16,
            2 => ((c[0] as u32) << 16) | ((c[1] as u32) << 8),
            _ => ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32),
        };
        s.push(T[(n >> 18 & 63) as usize] as char);
        s.push(T[(n >> 12 & 63) as usize] as char);
        s.push(if c.len() > 1 { T[(n >> 6 & 63) as usize] as char } else { '=' });
        s.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    s
}

/// Decode base64 (whitespace and `=` padding tolerated/ignored -- GitHub's
/// Contents API returns its `content` field with embedded newlines every
/// 60 chars). Used to read a file's content straight out of the SAME
/// metadata response `gh api contents/...` already returns, instead of a
/// second request to its `download_url` -- see the comment at
/// `fetch_index_file`'s call site for why that second request is unsafe.
fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = s
        .bytes()
        .filter(|&b| !b.is_ascii_whitespace() && b != b'=')
        .collect();
    let mut out = Vec::with_capacity(clean.len() / 4 * 3 + 3);
    for chunk in clean.chunks(4) {
        let mut vals = [0u32; 4];
        for (i, &c) in chunk.iter().enumerate() {
            vals[i] = val(c)
                .ok_or_else(|| format!("base64_decode: invalid character {:?}", c as char))?;
        }
        let n = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

/// Compute the SHA-256 hex digest of a file.
/// Tries `sha256sum` first (Linux/macOS/Git-Bash), then `certutil` (Windows).
fn sha256_file(path: &Path) -> Result<String, String> {
    let p = path.to_string_lossy().into_owned();
    if let Ok(out) = std::process::Command::new("sha256sum").arg(&p).output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            // GNU coreutils prefixes the whole line with `\` when the filename
            // contains a backslash or newline (common on Windows paths), which
            // glues onto the hash since there's no space before it. Strip it
            // before validating, or the checksum comes out corrupted with a
            // stray leading backslash.
            if let Some(tok) = s.split_whitespace().next() {
                let h = tok.strip_prefix('\\').unwrap_or(tok);
                if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Ok(h.to_lowercase());
                }
            }
        }
    }
    let out = std::process::Command::new("certutil")
        .args(["-hashfile", &p, "SHA256"])
        .output()
        .map_err(|e| format!("sha256sum / certutil not found: {e}"))?;
    if !out.status.success() {
        return Err(format!("certutil failed on '{}'", path.display()));
    }
    let s = String::from_utf8_lossy(&out.stdout);
    for line in s.lines().skip(1) {
        let h = line.trim().replace(' ', "");
        if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(h.to_lowercase());
        }
    }
    Err("could not parse SHA-256 from certutil output".to_string())
}

/// Build `<name>-<version>.tar.gz` from `src_dir` into `out_dir`.
/// The archive top-level directory is `<name>-<version>/`.
fn build_tarball(
    src_dir: &Path,
    name: &str,
    version: &str,
    out_dir: &Path,
) -> Result<PathBuf, String> {
    let stage_name = format!("{}-{}", name, version);
    let stage_dir = out_dir.join(&stage_name);
    copy_dir_vani(src_dir, &stage_dir)?;
    let tarball = out_dir.join(format!("{}.tar.gz", stage_name));
    let st = std::process::Command::new("tar")
        .args([
            "-czf",
            &tarball.to_string_lossy().into_owned(),
            "-C",
            &out_dir.to_string_lossy().into_owned(),
            &stage_name,
        ])
        .status()
        .map_err(|e| format!("tar not found: {e}"))?;
    if !st.success() {
        return Err(format!("tar failed creating '{}'", tarball.display()));
    }
    let _ = std::fs::remove_dir_all(&stage_dir);
    Ok(tarball)
}

/// Fetch the current `index/<name>.json` from kosh-index via GitHub API.
/// Returns `(raw_content, file_sha)` if it exists, `None` if not found.
fn fetch_index_file(name: &str) -> Result<Option<(String, String)>, String> {
    let api_path = format!(
        "repos/enthusiasticgeek/kosh-index/contents/index/{}.json",
        name
    );
    let out = std::process::Command::new("gh")
        .args(["api", &api_path])
        .output()
        .map_err(|e| format!("gh not found: {e}. Install GitHub CLI to publish."))?;
    if !out.status.success() {
        return Ok(None); // 404 → file does not exist yet
    }
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("gh api JSON: {e}"))?;
    let file_sha = meta["sha"].as_str().unwrap_or("").to_string();
    // Decode the base64 `content` field ALREADY present in this same
    // metadata response, rather than a second request to `download_url`
    // (raw.githubusercontent.com). That URL is served through a CDN that
    // can lag several minutes behind a just-pushed commit -- found via a
    // real registry-index corruption: publishing 3 versions of the same
    // package in quick succession (vani-ml v0.4.0/v0.5.0/v0.6.0) silently
    // DROPPED the v0.5.0 index entry, because the v0.6.0 publish's
    // "existing content" fetch returned a CDN-cached copy from BEFORE the
    // v0.5.0 commit, so its append landed on top of a stale base and
    // overwrote the real v0.5.0 line -- the push still succeeded because
    // its `sha` check was validated against the metadata call (always
    // fresh), not the stale cached content actually being appended to.
    let content_b64 = meta["content"].as_str().unwrap_or("");
    if content_b64.is_empty() {
        return Err("gh api: missing content field in response".to_string());
    }
    let bytes = base64_decode(content_b64)?;
    let content = String::from_utf8(bytes)
        .map_err(|e| format!("gh api content: not valid UTF-8: {e}"))?;
    Ok(Some((content, file_sha)))
}

/// Push updated `index/<name>.json` to kosh-index via the GitHub Contents API.
/// If `file_sha` is `Some`, this is an update; if `None`, a new file is created.
fn push_index_update(
    name: &str,
    new_content: &str,
    file_sha: Option<&str>,
    commit_msg: &str,
) -> Result<(), String> {
    let api_path = format!(
        "repos/enthusiasticgeek/kosh-index/contents/index/{}.json",
        name
    );
    let encoded = base64_encode(new_content.as_bytes());
    let mut body = serde_json::json!({
        "message": commit_msg,
        "content": encoded,
    });
    if let Some(sha) = file_sha {
        body["sha"] = serde_json::Value::String(sha.to_string());
    }
    let body_str = body.to_string();
    let mut child = std::process::Command::new("gh")
        .args(["api", &api_path, "--method", "PUT", "--input", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("gh not found: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(body_str.as_bytes())
            .map_err(|e| format!("gh stdin: {e}"))?;
    }
    let result = child.wait_with_output().map_err(|e| format!("gh wait: {e}"))?;
    if !result.status.success() {
        let msg = String::from_utf8_lossy(&result.stderr);
        return Err(format!("gh api PUT failed: {}", msg.trim()));
    }
    Ok(())
}

/// Return the date as "YYYY-MM-DD" using the system clock (no external deps).
fn today_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut days = secs / 86400;
    let mut y = 1970u32;
    loop {
        let dy = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 366u64 } else { 365 };
        if days < dy { break; }
        days -= dy;
        y += 1;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let mdays: [u64; 12] = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 1u32;
    for &md in &mdays {
        if days < md { break; }
        days -= md;
        m += 1;
    }
    format!("{:04}-{:02}-{:02}", y, m, days + 1)
}

/// Return the authenticated GitHub username via the `gh` CLI.
fn get_gh_username() -> Result<String, String> {
    let out = std::process::Command::new("gh")
        .args(["api", "user", "--jq", ".login"])
        .output()
        .map_err(|e| format!("gh not found: {e}. Run `gh auth login` first."))?;
    if !out.status.success() {
        return Err("gh: could not identify authenticated user. Run `gh auth login`.".to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Fetch `governance.json` from the registry via the GitHub Contents API.
/// Returns `(parsed_json, file_sha)`.
fn fetch_governance_with_sha(registry: &str) -> Result<(serde_json::Value, String), String> {
    // Derive the API path from the registry URL.
    // Default registry lives in enthusiasticgeek/kosh-index.
    let api_path = if registry == DEFAULT_REGISTRY {
        "repos/enthusiasticgeek/kosh-index/contents/governance.json".to_string()
    } else {
        return Err(format!("non-default registries are not yet supported: {registry}"));
    };
    let out = std::process::Command::new("gh")
        .args(["api", &api_path])
        .output()
        .map_err(|e| format!("gh not found: {e}"))?;
    if !out.status.success() {
        return Err("could not fetch governance.json from registry".to_string());
    }
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("gh api: {e}"))?;
    let file_sha = meta["sha"].as_str().unwrap_or("").to_string();
    // Decode `content` directly from this same metadata response rather
    // than a second `download_url` (CDN-cached) request -- same fix as
    // `fetch_index_file`'s, same staleness-corruption risk if two
    // governance updates (e.g. approving two publishers) happen close
    // together.
    let content_b64 = meta["content"].as_str().unwrap_or("");
    let bytes = base64_decode(content_b64)?;
    let content = String::from_utf8(bytes)
        .map_err(|e| format!("gh api content: not valid UTF-8: {e}"))?;
    let gov: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| format!("governance.json: {e}"))?;
    Ok((gov, file_sha))
}

/// Push an updated `governance.json` back to the registry via GitHub API.
fn push_governance_update(
    gov: &serde_json::Value,
    file_sha: &str,
    commit_msg: &str,
) -> Result<(), String> {
    let api_path = "repos/enthusiasticgeek/kosh-index/contents/governance.json";
    let pretty =
        serde_json::to_string_pretty(gov).map_err(|e| format!("serialize governance: {e}"))?;
    let encoded = base64_encode(format!("{pretty}\n").as_bytes());
    let body = serde_json::json!({ "message": commit_msg, "content": encoded, "sha": file_sha });
    let body_str = body.to_string();
    let mut child = std::process::Command::new("gh")
        .args(["api", api_path, "--method", "PUT", "--input", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("gh: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin.write_all(body_str.as_bytes()).map_err(|e| format!("gh stdin: {e}"))?;
    }
    let res = child.wait_with_output().map_err(|e| format!("gh wait: {e}"))?;
    if !res.status.success() {
        let msg = String::from_utf8_lossy(&res.stderr);
        return Err(format!("gh api PUT failed: {}", msg.trim()));
    }
    Ok(())
}

/// Gate `vanic publish`: verifies the authenticated `gh` user against
/// `governance.json → allowed_publishers` and checks the blacklist.
///
/// Governance lives entirely in `governance.json` — transferring to a
/// committee or a new registry URL requires no compiler change.
fn check_publish_auth(registry: &str) -> Result<(), String> {
    let (gov, _) = fetch_governance_with_sha(registry)?;
    let current = get_gh_username()?;

    // Check blacklist first.
    if let Some(bl) = gov["blacklisted"].as_array() {
        if let Some(entry) = bl.iter().find(|v| v["username"].as_str() == Some(&current)) {
            let reason = entry["reason"].as_str().unwrap_or("policy violation");
            let since = entry["since"].as_str().unwrap_or("unknown");
            let gov_url = gov["governance_url"].as_str().unwrap_or(registry);
            return Err(format!(
                "publish rejected: '{current}' is blacklisted from this registry.\n\
                 Reason: {reason}\n\
                 Since:  {since}\n\
                 To appeal, open an issue at {gov_url}"
            ));
        }
    }

    let allowed: Vec<String> = gov["allowed_publishers"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();

    if !allowed.contains(&current) {
        let is_pending = gov["pending_publishers"]
            .as_array()
            .map(|a| a.iter().any(|v| v["username"].as_str() == Some(&current)))
            .unwrap_or(false);
        let agreement_url = gov["agreement_url"].as_str().unwrap_or("");
        let gov_url = gov["governance_url"].as_str().unwrap_or(registry);

        if is_pending {
            return Err(format!(
                "publish rejected: '{current}' has applied but is awaiting operator approval.\n\
                 You will be notified via your GitHub issue when approved.\n\
                 See {gov_url}"
            ));
        }
        return Err(format!(
            "publish rejected: '{current}' is not an authorized publisher.\n\
             To apply:\n\
               1. Read the agreement: {agreement_url}\n\
               2. Run: vanic apply-publisher --accept-agreement\n\
             Authorized: {}",
            allowed.join(", ")
        ));
    }
    Ok(())
}

/// Show the Publisher Agreement (no flag) or submit a publisher application
/// (with `--accept-agreement`).
pub fn apply_publisher(registry: &str, accept_agreement: bool) -> Result<(), String> {
    let (gov, _) = fetch_governance_with_sha(registry)?;
    let agreement_url = gov["agreement_url"].as_str().unwrap_or("");
    let agreement_version = gov["agreement_version"].as_str().unwrap_or("1.0");
    let gov_url = gov["governance_url"].as_str().unwrap_or(registry);

    if !accept_agreement {
        // Print the agreement and instructions.
        if !agreement_url.is_empty() {
            let text = http_get_text(agreement_url)?;
            println!("{text}");
        }
        println!("\n─────────────────────────────────────────────────");
        println!("To submit your application, re-run with --accept-agreement:");
        println!("  vanic apply-publisher --accept-agreement");
        return Ok(());
    }

    let current = get_gh_username()?;

    // Already approved?
    let allowed: Vec<String> = gov["allowed_publishers"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if allowed.contains(&current) {
        println!("'{current}' is already an authorized publisher. No action needed.");
        return Ok(());
    }

    // Blacklisted?
    if gov["blacklisted"]
        .as_array()
        .map(|a| a.iter().any(|v| v["username"].as_str() == Some(&current)))
        .unwrap_or(false)
    {
        return Err(format!(
            "'{current}' is blacklisted from this registry.\n\
             To appeal, open an issue at {gov_url}"
        ));
    }

    // Already pending?
    if gov["pending_publishers"]
        .as_array()
        .map(|a| a.iter().any(|v| v["username"].as_str() == Some(&current)))
        .unwrap_or(false)
    {
        println!("'{current}' already has a pending application. Wait for operator approval.");
        println!("See {gov_url}");
        return Ok(());
    }

    // Create a GitHub issue recording agreement acceptance.
    let issue_title = format!("Publisher application: {current}");
    let issue_body = format!(
        "## Publisher Application\n\n\
         **GitHub username**: `{current}`  \n\
         **Agreement version accepted**: {agreement_version}  \n\
         **Agreement URL**: {agreement_url}  \n\
         **Applied**: {}  \n\n\
         I have read and agree to the Kosh Publisher Agreement in full.  \n\
         I understand that publishing malware, harmful code, or content that \
         violates the agreement will result in immediate revocation, removal \
         of my packages, and possible legal action.\n\n\
         Please review my application and add me to `allowed_publishers` in \
         `governance.json`.",
        today_iso()
    );

    let out = std::process::Command::new("gh")
        .args([
            "issue", "create",
            "--repo", "enthusiasticgeek/kosh-index",
            "--title", &issue_title,
            "--body", &issue_body,
        ])
        .output()
        .map_err(|e| format!("gh not found: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("failed to create GitHub issue: {}", msg.trim()));
    }
    let issue_url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    println!("Application submitted: {issue_url}");
    println!("The operator will review your application and notify you via the issue.");
    Ok(())
}

/// Admin: approve a pending publisher (only operator can call this).
pub fn registry_approve(registry: &str, username: &str) -> Result<(), String> {
    check_publish_auth(registry)?; // only existing publishers (= operator) may approve
    let (mut gov, sha) = fetch_governance_with_sha(registry)?;

    // Add to allowed_publishers if absent.
    if let Some(arr) = gov["allowed_publishers"].as_array_mut() {
        if !arr.iter().any(|v| v.as_str() == Some(username)) {
            arr.push(serde_json::Value::String(username.to_string()));
        }
    }
    // Remove from pending_publishers.
    if let Some(arr) = gov["pending_publishers"].as_array_mut() {
        arr.retain(|v| v["username"].as_str() != Some(username));
    }
    // Remove from blacklisted (handles unban via approve).
    if let Some(arr) = gov["blacklisted"].as_array_mut() {
        arr.retain(|v| v["username"].as_str() != Some(username));
    }

    let msg = format!("governance: approve publisher '{username}'");
    push_governance_update(&gov, &sha, &msg)?;
    println!("'{username}' approved as a publisher.");
    Ok(())
}

/// Admin: blacklist a publisher (only operator can call this).
/// Removes the user from allowed and pending lists, adds to blacklisted.
pub fn registry_blacklist(
    registry: &str,
    username: &str,
    reason: &str,
) -> Result<(), String> {
    check_publish_auth(registry)?;
    let (mut gov, sha) = fetch_governance_with_sha(registry)?;

    if let Some(arr) = gov["allowed_publishers"].as_array_mut() {
        arr.retain(|v| v.as_str() != Some(username));
    }
    if let Some(arr) = gov["pending_publishers"].as_array_mut() {
        arr.retain(|v| v["username"].as_str() != Some(username));
    }
    if let Some(arr) = gov["blacklisted"].as_array_mut() {
        if !arr.iter().any(|v| v["username"].as_str() == Some(username)) {
            arr.push(serde_json::json!({
                "username": username,
                "reason": reason,
                "since": today_iso(),
            }));
        }
    }

    let msg = format!("governance: blacklist '{username}'");
    push_governance_update(&gov, &sha, &msg)?;
    println!("'{username}' has been blacklisted. Reason: {reason}");
    Ok(())
}

/// Publish the current package to the Kosh registry.
///
/// 1. Checks `governance.allowed_publishers` in registry `config.json`.
/// 2. Runs the `audit-safety` #[bounded_stack]/#[wcet] coverage gate
///    (skippable with `allow_partial_coverage`, added 2026-07-21).
/// 3. Builds a `<name>-<version>.tar.gz` tarball (*.vani + vani.toml only).
/// 4. Computes its SHA-256.
/// 5. Creates a GitHub Release in `kosh-index` with the tarball as asset.
/// 6. Appends a NDJSON line to `index/<name>.json` in `kosh-index`.
/// 2026-12-25: run every test program of a package (`test/*.vani`,
/// `tests/*.vani` with a `fn main`) on both backends with this vanic, for
/// the publish gate and the release notes' "Tested" section. Returns one
/// `(file, backend, passed)` row per run.
pub fn run_package_tests(root: &Path, on_status: &dyn Fn(&str)) -> Result<Vec<(String, &'static str, bool)>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for dir in ["test", "tests"] {
        if let Ok(rd) = std::fs::read_dir(root.join(dir)) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map_or(false, |x| x == "vani")
                    && std::fs::read_to_string(&p).map_or(false, |t| t.contains("fn main"))
                {
                    files.push(p);
                }
            }
        }
    }
    files.sort();
    let mut rows = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(root).unwrap_or(f).to_string_lossy().into_owned();
        for (be, extra) in [("llvm", None), ("c", Some("--backend=c"))] {
            let mut cmd = std::process::Command::new(&exe);
            cmd.current_dir(root).arg("run").arg(&rel);
            if let Some(x) = extra { cmd.arg(x); }
            let ok = cmd.output().map(|o| o.status.success()).unwrap_or(false);
            on_status(&format!("  test {} [{}]: {}", rel, be, if ok { "PASS" } else { "FAIL" }));
            rows.push((rel.clone(), be, ok));
        }
    }
    Ok(rows)
}

/// Markdown body of a release: what this vanic verified at publish time.
fn release_notes(audit: &str, tests: &Result<Vec<(String, &'static str, bool)>, String>, skip_reason: Option<&str>) -> String {
    let mut s = String::from("Published via `vanic publish`.\n\n### Tested\n\n");
    s.push_str(&format!("- vanic {} on {}-{}\n", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH, std::env::consts::OS));
    s.push_str(&format!("- audit-safety: {}\n", audit));
    match (skip_reason, tests) {
        (Some(r), _) => s.push_str(&format!("- tests: NOT RUN ({})\n", r)),
        (None, Ok(rows)) if rows.is_empty() => s.push_str("- tests: none found (`test/*.vani` with `fn main`)\n"),
        (None, Ok(rows)) => {
            s.push_str("- tests (both backends):\n\n| test | llvm | c |\n|---|---|---|\n");
            let mut names: Vec<&String> = rows.iter().map(|r| &r.0).collect();
            names.dedup();
            for n in names {
                let get = |b: &str| rows.iter().find(|r| &r.0 == n && r.1 == b).map_or("-", |r| if r.2 { "pass" } else { "FAIL" });
                s.push_str(&format!("| `{}` | {} | {} |\n", n, get("llvm"), get("c")));
            }
        }
        (None, Err(e)) => s.push_str(&format!("- tests: error ({})\n", e)),
    }
    s.push_str("\nCross-target builds (x86_64, aarch64, armv6, riscv64): see kosh-index's `targets` CI workflow.\n");
    s
}

pub fn publish_package<F: Fn(&str)>(
    manifest_path: &Path,
    allow_partial_coverage: bool,
    skip_tests: Option<String>,
    dry_run: bool,
    on_status: F,
) -> Result<PublishResult, String> {
    // Set cafile before any HTTP calls (auth check fetches governance.json).
    if let Ok(m) = load_manifest(manifest_path) {
        set_cafile(m.registry_cafile);
    }
    if !dry_run {
        on_status("  checking publish authorization...");
        check_publish_auth(DEFAULT_REGISTRY)?;
    }

    let manifest = load_manifest(manifest_path).map_err(|e| e.to_string())?;
    let version = manifest.package_version.clone().ok_or_else(|| {
        "vani.toml: [package].version is required for `vanic publish`".to_string()
    })?;
    let name = manifest.package_name.clone();

    let mut audit_summary = String::from("skipped (--allow-partial-safety-coverage)");
    if allow_partial_coverage {
        on_status("  audit-safety: skipped (--allow-partial-safety-coverage).");
    } else {
        on_status("  running audit-safety (#[bounded_stack]/#[wcet] coverage)...");
        // Library mode: package entries (`src/lib.vani`) have no `fn main()`.
        let (checked, file_map) = crate::compile_library_path(&manifest.entry_path).map_err(
            |(map, diagnostics)| {
                crate::diagnostic::format_diagnostics_with_files(&map, &diagnostics)
            },
        )?;
        let report = crate::safety::audit_safety_coverage(&checked.ir, Some(&file_map));
        if !report.passed() {
            let text = crate::safety::format_coverage_text(&report, &file_map);
            return Err(format!(
                "{}\nRefusing to publish with incomplete safety-attribute coverage. \
                 Add the attributes shown above, or re-run with \
                 --allow-partial-safety-coverage if this is intentional.",
                text
            ));
        }
        on_status(&format!(
            "  audit-safety: OK ({} function(s) checked).",
            report.checked
        ));
        audit_summary = format!("OK ({} functions)", report.checked);
    }

    // 2026-12-25: test gate. Every test program must pass on both backends
    // (or `--skip-tests "<reason>"`, recorded in the release notes).
    let tests = if skip_tests.is_some() {
        on_status("  tests: skipped (--skip-tests).");
        Ok(Vec::new())
    } else {
        on_status("  running package tests on both backends...");
        run_package_tests(&manifest.root_dir, &on_status)
    };
    if let Ok(rows) = &tests {
        let failed: Vec<String> = rows.iter().filter(|r| !r.2).map(|r| format!("{} [{}]", r.0, r.1)).collect();
        if !failed.is_empty() {
            return Err(format!(
                "Refusing to publish: test(s) failed: {}. Fix them, or pass --skip-tests \"<reason>\" \
                 if they cannot run here (the reason goes into the release notes).",
                failed.join(", ")
            ));
        }
    }
    let notes = release_notes(&audit_summary, &tests, skip_tests.as_deref());
    if dry_run {
        on_status("  --dry-run: all gates passed; nothing uploaded. Release notes would be:\n");
        on_status(&notes);
        return Ok(PublishResult { name, version, cksum: String::new(), release_url: "(dry run)".to_string() });
    }

    on_status(&format!("  building tarball for {} v{}...", name, version));
    let tmp = std::env::temp_dir().join(format!("vanic-publish-{}-{}", name, version));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("temp dir: {e}"))?;
    let tarball = build_tarball(&manifest.root_dir, &name, &version, &tmp)?;

    on_status("  computing SHA-256...");
    let cksum = sha256_file(&tarball)?;
    on_status(&format!("  cksum: {cksum}"));

    let tag = format!("{}-v{}", name, version);
    on_status(&format!("  creating GitHub release {tag}..."));
    let rel = std::process::Command::new("gh")
        .args([
            "release",
            "create",
            &tag,
            "--repo",
            "enthusiasticgeek/kosh-index",
            "--title",
            &format!("{} v{}", name, version),
            "--notes",
            &notes,
            &tarball.to_string_lossy().into_owned(),
        ])
        .output()
        .map_err(|e| format!("gh not found: {e}"))?;
    if !rel.status.success() {
        let msg = String::from_utf8_lossy(&rel.stderr);
        return Err(format!("gh release create failed: {}", msg.trim()));
    }
    let release_url = String::from_utf8_lossy(&rel.stdout).trim().to_string();
    on_status(&format!("  release: {release_url}"));

    on_status("  updating registry index...");
    let new_line = serde_json::json!({
        "name": name,
        "version": version,
        "deps": [],
        "cksum": cksum,
        "yanked": false,
    })
    .to_string();

    let (new_content, file_sha) = match fetch_index_file(&name)? {
        Some((mut existing, sha)) => {
            if !existing.ends_with('\n') {
                existing.push('\n');
            }
            existing.push_str(&new_line);
            existing.push('\n');
            (existing, Some(sha))
        }
        None => (format!("{new_line}\n"), None),
    };

    let commit_msg = format!("index: add {} v{}", name, version);
    push_index_update(&name, &new_content, file_sha.as_deref(), &commit_msg)?;
    on_status("  index updated.");

    let _ = std::fs::remove_dir_all(&tmp);

    Ok(PublishResult { name, version, cksum, release_url })
}

// ── Kosh remove ──────────────────────────────────────────────────────────────

/// Remove a `[deps]` entry from `vani.toml` by name.
/// Returns `true` if found and removed, `false` if the dep was not present.
pub fn remove_dep_from_manifest(manifest_path: &Path, name: &str) -> Result<bool, String> {
    let existing = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("read '{}': {e}", manifest_path.display()))?;
    let mut out: Vec<String> = Vec::new();
    let mut in_deps = false;
    let mut found = false;
    for raw in existing.lines() {
        let t = raw.trim();
        if t == "[deps]" {
            in_deps = true;
            out.push(raw.to_string());
            continue;
        }
        if t.starts_with('[') {
            in_deps = false;
        }
        if in_deps {
            let key = t.split('=').next().unwrap_or("").trim();
            if key == name {
                found = true;
                continue;
            }
        }
        out.push(raw.to_string());
    }
    if !found {
        return Ok(false);
    }
    let mut content = out.join("\n");
    if !content.ends_with('\n') {
        content.push('\n');
    }
    std::fs::write(manifest_path, content)
        .map_err(|e| format!("write '{}': {e}", manifest_path.display()))?;
    Ok(true)
}

/// Full `vanic remove` operation: removes dep from `vani.toml`, deletes
/// `vendor/<name>/`, and rewrites `vani.lock`.
pub fn registry_remove<F: Fn(&str)>(
    manifest_path: &Path,
    pkg_name: &str,
    on_status: F,
) -> Result<(), String> {
    on_status(&format!("  removing {pkg_name} from vani.toml..."));
    let removed = remove_dep_from_manifest(manifest_path, pkg_name)?;
    if !removed {
        return Err(format!("'{pkg_name}' is not in [deps]"));
    }
    let root_dir = manifest_path.parent().unwrap_or(Path::new("."));
    let vendor_dir = root_dir.join("vendor").join(pkg_name);
    if vendor_dir.exists() {
        on_status(&format!("  removing vendor/{pkg_name}/..."));
        std::fs::remove_dir_all(&vendor_dir)
            .map_err(|e| format!("remove vendor/{pkg_name}: {e}"))?;
    }
    let updated = load_manifest(manifest_path).map_err(|e| e.to_string())?;
    write_lockfile(&updated)?;
    Ok(())
}

// ── Kosh search ──────────────────────────────────────────────────────────────

/// One row in the `vanic search` output.
pub struct SearchResult {
    pub name: String,
    pub latest_version: String,
    pub version_count: usize,
    pub yanked_count: usize,
}

/// List packages from the registry, optionally filtered by a substring query.
/// Uses the GitHub Contents API to enumerate `index/*.json` files, then
/// fetches each via `download_url` (avoids base64 decode).
pub fn registry_search(
    _registry: &str,
    query: Option<&str>,
) -> Result<Vec<SearchResult>, String> {
    let api_path = "repos/enthusiasticgeek/kosh-index/contents/index/";
    let out = std::process::Command::new("gh")
        .args(["api", api_path])
        .output()
        .map_err(|e| format!("gh not found: {e}. Install GitHub CLI to search registry."))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("gh api failed: {}", msg.trim()));
    }
    let files: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("gh api JSON: {e}"))?;
    let file_arr = files.as_array().ok_or("registry index/ response is not an array")?;

    let mut results: Vec<SearchResult> = Vec::new();
    for f in file_arr {
        let fname = f["name"].as_str().unwrap_or("");
        if !fname.ends_with(".json") {
            continue;
        }
        let pkg_name = fname.trim_end_matches(".json");
        if let Some(q) = query {
            if !pkg_name.contains(q) {
                continue;
            }
        }
        let download_url = f["download_url"].as_str().unwrap_or("");
        if download_url.is_empty() {
            continue;
        }
        let content = http_get_text(download_url)?;
        let mut best: Option<(u64, u64, u64)> = None;
        let mut best_version = String::new();
        let mut version_count = 0usize;
        let mut yanked_count = 0usize;
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: serde_json::Value = serde_json::from_str(line)
                .map_err(|e| format!("registry: bad JSON for '{pkg_name}': {e}"))?;
            if v["yanked"].as_bool().unwrap_or(false) {
                yanked_count += 1;
                continue;
            }
            version_count += 1;
            let ver_str = v["version"].as_str().unwrap_or("");
            if let Some(ver) = parse_version(ver_str) {
                if best.is_none() || ver > best.unwrap() {
                    best = Some(ver);
                    best_version = ver_str.to_string();
                }
            }
        }
        results.push(SearchResult {
            name: pkg_name.to_string(),
            latest_version: best_version,
            version_count,
            yanked_count,
        });
    }
    Ok(results)
}

// ── Kosh update ──────────────────────────────────────────────────────────────

/// Per-dep outcome from `vanic update`.
pub struct UpdateResult {
    pub name: String,
    pub old_version: String,
    pub new_version: String,
    /// `true` when the dep was actually re-downloaded + extracted.
    pub updated: bool,
}

/// Re-resolve all registry deps to their latest allowed version.
/// Only deps whose `path_rel` starts with `"./vendor/"` are treated as
/// registry deps; path-only local deps are left untouched.
pub fn registry_update<F: Fn(&str)>(
    manifest_path: &Path,
    on_status: F,
) -> Result<Vec<UpdateResult>, String> {
    let manifest = load_manifest(manifest_path).map_err(|e| e.to_string())?;
    set_cafile(manifest.registry_cafile.clone());
    let dl_template = fetch_registry_dl_template(DEFAULT_REGISTRY);
    let root_dir = manifest_path.parent().unwrap_or(Path::new("."));
    let mut results: Vec<UpdateResult> = Vec::new();

    for dep in &manifest.deps {
        if !dep.path_rel.starts_with("./vendor/") {
            continue;
        }
        on_status(&format!("  checking {} for updates...", dep.name));
        let entry = match fetch_best_version(
            DEFAULT_REGISTRY,
            &dep.name,
            dep.version_req.as_deref(),
        ) {
            Ok(e) => e,
            Err(e) => {
                on_status(&format!("  warning: could not fetch {}: {e}", dep.name));
                continue;
            }
        };

        let old_version =
            dep.resolved_version.clone().unwrap_or_else(|| "0.0.0".to_string());
        let old = parse_version(&old_version).unwrap_or((0, 0, 0));
        let new = parse_version(&entry.version).unwrap_or((0, 0, 0));

        if new <= old {
            on_status(&format!("  {} v{} is up-to-date", dep.name, old_version));
            results.push(UpdateResult {
                name: dep.name.clone(),
                old_version,
                new_version: entry.version,
                updated: false,
            });
            continue;
        }

        on_status(&format!(
            "  updating {} v{} → v{}...",
            dep.name, old_version, entry.version
        ));

        let dl_url = dl_template
            .replace("{name}", &entry.name)
            .replace("{version}", &entry.version);
        let tmp_dir = std::env::temp_dir()
            .join(format!("vanic-update-{}-{}", entry.name, entry.version));
        let tarball =
            tmp_dir.join(format!("{}-{}.tar.gz", entry.name, entry.version));
        std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("temp dir: {e}"))?;
        http_get_file(&dl_url, &tarball)?;

        on_status("  verifying checksum...");
        let dl_cksum = sha256_file(&tarball)?;
        if dl_cksum != entry.cksum {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(format!(
                "checksum mismatch for '{}' v{}: expected {} got {}",
                dep.name, entry.version, entry.cksum, dl_cksum
            ));
        }

        let vendor_dest = root_dir.join("vendor").join(&entry.name);
        if vendor_dest.exists() {
            std::fs::remove_dir_all(&vendor_dest)
                .map_err(|e| format!("remove old vendor/{}: {e}", entry.name))?;
        }
        on_status(&format!("  extracting to {}...", vendor_dest.display()));
        extract_tar_gz(&tarball, &vendor_dest)?;

        let constraint_str = dep.version_req.clone()
            .unwrap_or_else(|| format!("^{}", entry.version));
        add_dep_to_manifest(manifest_path, &dep.name, &dep.path_rel, Some(&constraint_str))?;
        let _ = std::fs::remove_dir_all(&tmp_dir);

        results.push(UpdateResult {
            name: dep.name.clone(),
            old_version,
            new_version: entry.version,
            updated: true,
        });
    }

    let updated_manifest = load_manifest(manifest_path).map_err(|e| e.to_string())?;
    write_lockfile(&updated_manifest)?;
    Ok(results)
}

// ── end Kosh registry ────────────────────────────────────────────────────────

/// Parse a TOML inline-table body (the part between `{` and `}`).
/// Handles comma-separated `key = "value"` pairs. Values must be
/// quoted strings. Returns a map of key → value.
fn parse_inline_table(
    inner: &str,
    line: usize,
) -> Result<HashMap<String, String>, ManifestError> {
    let mut map = HashMap::new();
    for part in inner.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let eq = part.find('=').ok_or_else(|| ManifestError::Parse {
            line,
            message: format!("inline table: expected `key = \"value\"`, got `{}`", part),
        })?;
        let k = part[..eq].trim().to_string();
        let v_raw = part[eq + 1..].trim();
        if !v_raw.starts_with('"') {
            return Err(ManifestError::Parse {
                line,
                message: format!("inline table key `{}`: value must be a quoted string", k),
            });
        }
        let after_open = &v_raw[1..];
        let qclose = after_open.find('"').ok_or_else(|| ManifestError::Parse {
            line,
            message: format!("inline table key `{}`: missing closing quote", k),
        })?;
        map.insert(k, after_open[..qclose].to_string());
    }
    Ok(map)
}

// Minimal TOML subset parser.
//
// Kosh pre-registry: now accepts multi-key inline tables in [deps]:
//   math = { path = "../math-lib", version = "^1.0" }
// and `[package].version = "0.1.0"`.
//
// Returns the regular section map plus a Vec of
// (dep_name, dep_path_rel, Option<version_req>) triples.
fn parse_toml_minimal(
    source: &str,
) -> Result<
    (
        HashMap<String, HashMap<String, String>>,
        Vec<(String, String, Option<String>)>,
    ),
    ManifestError,
> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut deps: Vec<(String, String, Option<String>)> = Vec::new();
    let mut current_section: Option<String> = None;
    for (lineno_zero, raw) in source.lines().enumerate() {
        let line_no = lineno_zero + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            let end = trimmed.find(']').ok_or(ManifestError::Parse {
                line: line_no,
                message: "section header missing closing `]`".into(),
            })?;
            let name = trimmed[1..end].trim();
            match name {
                "package" | "deps" | "registry" => {}
                other => return Err(ManifestError::UnknownSection(other.into())),
            }
            current_section = Some(name.to_string());
            sections.entry(name.to_string()).or_default();
            continue;
        }
        let eq = trimmed.find('=').ok_or(ManifestError::Parse {
            line: line_no,
            message: "expected `key = …`".into(),
        })?;
        let key = trimmed[..eq].trim().to_string();
        let value_raw = trimmed[eq + 1..].trim();
        let section = current_section.as_deref().ok_or(ManifestError::Parse {
            line: line_no,
            message: "key/value outside any [section]".into(),
        })?;
        // [deps] entries: `name = { path = "...", version = "^1.0" }`
        if section == "deps" && value_raw.starts_with('{') {
            let close = value_raw.rfind('}').ok_or(ManifestError::Parse {
                line: line_no,
                message: "inline table missing closing `}`".into(),
            })?;
            let inner = &value_raw[1..close];
            let kv = parse_inline_table(inner, line_no)?;
            let path_val = kv.get("path").ok_or_else(|| ManifestError::Parse {
                line: line_no,
                message: format!("deps `{}`: inline table must contain `path = \"...\"`", key),
            })?.clone();
            // Reject unrecognised keys (future-proofing).
            for k in kv.keys() {
                if k != "path" && k != "version" {
                    return Err(ManifestError::Parse {
                        line: line_no,
                        message: format!(
                            "deps `{}`: unrecognised key `{}`; valid keys are `path`, `version`",
                            key, k
                        ),
                    });
                }
            }
            let version_req = kv.get("version").cloned();
            deps.push((key, path_val, version_req));
            continue;
        }
        if !value_raw.starts_with('"') {
            return Err(ManifestError::Parse {
                line: line_no,
                message: format!(
                    "value of `{}` must be a quoted string (or an inline \
                     table `{{ path = \"...\" }}` in [deps])",
                    key
                ),
            });
        }
        // Strip trailing comment after the closing quote.
        let after_open = &value_raw[1..];
        let close = after_open.find('"').ok_or(ManifestError::Parse {
            line: line_no,
            message: "string value missing closing `\"`".into(),
        })?;
        let value = after_open[..close].to_string();
        sections
            .entry(section.to_string())
            .or_default()
            .insert(key, value);
    }
    Ok((sections, deps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_manifest() {
        let s = r#"
            [package]
            name = "my_project"
            entry = "src/main.vani"
        "#;
        let (sections, _deps) = parse_toml_minimal(s).expect("parses");
        assert_eq!(sections["package"]["name"], "my_project");
        assert_eq!(sections["package"]["entry"], "src/main.vani");
    }

    #[test]
    fn tolerates_comments_and_blank_lines() {
        let s = "\
            # leading comment\n\
            \n\
            [package]\n\
            # mid-section\n\
            name = \"x\"\n\
            entry = \"e.vani\"  # trailing comment\n\
        ";
        let (sections, _deps) = parse_toml_minimal(s).expect("parses");
        assert_eq!(sections["package"]["entry"], "e.vani");
    }

    #[test]
    fn rejects_unknown_section() {
        let s = "[unknown]\nfoo = \"bar\"\n";
        let err = parse_toml_minimal(s).expect_err("rejects");
        assert!(matches!(err, ManifestError::UnknownSection(ref n) if n == "unknown"));
    }

    #[test]
    fn rejects_non_string_value() {
        let s = "[package]\nname = 42\n";
        let err = parse_toml_minimal(s).expect_err("rejects");
        match err {
            ManifestError::Parse { message, .. } => {
                assert!(message.contains("quoted string"));
            }
            _ => panic!("expected Parse error, got {:?}", err),
        }
    }

    #[test]
    fn rejects_kv_outside_section() {
        let s = "name = \"x\"\n";
        let err = parse_toml_minimal(s).expect_err("rejects");
        match err {
            ManifestError::Parse { message, .. } => {
                assert!(message.contains("outside any"));
            }
            _ => panic!("expected Parse error, got {:?}", err),
        }
    }

    #[test]
    fn load_manifest_surfaces_missing_entry() {
        let dir = std::env::temp_dir().join(format!(
            "vani-manifest-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mf = dir.join("vani.toml");
        std::fs::write(&mf, "[package]\nname = \"x\"\n").unwrap();
        let err = load_manifest(&mf).expect_err("missing entry");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(
            err,
            ManifestError::MissingField { ref key, .. } if key == "entry"
        ));
    }

    #[test]
    fn copy_dir_vani_includes_native_ffi_shim_sources() {
        // 2026-08-20: copy_dir_vani (used by both `vanic publish`'s
        // tarball builder and `vanic vendor`) used to only carry
        // *.vani + vani.toml, silently dropping a C/CUDA shim file an
        // FFI-based package (vani-cuda) needs to ship alongside its
        // bindings. Confirm the native-source extensions now survive
        // the copy, and that an unrelated extension (a stray .o here)
        // still does NOT -- compiled binaries are deliberately never
        // vendored (platform/arch-specific, see copy_dir_vani's own
        // doc comment for why).
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let src = std::env::temp_dir().join(format!("vani-copytest-src-{}", nanos));
        let dst = std::env::temp_dir().join(format!("vani-copytest-dst-{}", nanos));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("lib.vani"), "fn main() -> i64 { return 0; }").unwrap();
        std::fs::write(src.join("vani.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::write(src.join("shim.c"), "int x;").unwrap();
        std::fs::write(src.join("shim.h"), "int x;").unwrap();
        std::fs::write(src.join("kernels.cu"), "__global__ void k() {}").unwrap();
        std::fs::write(src.join("kernels.cuh"), "void k();").unwrap();
        std::fs::write(src.join("shim.cpp"), "class X {};").unwrap();
        std::fs::write(src.join("shim.hpp"), "class X;").unwrap();
        std::fs::write(src.join("stale.o"), b"\x7fELF").unwrap();

        copy_dir_vani(&src, &dst).expect("copy succeeds");

        for name in [
            "lib.vani", "vani.toml", "shim.c", "shim.h", "kernels.cu", "kernels.cuh",
            "shim.cpp", "shim.hpp",
        ] {
            assert!(dst.join(name).exists(), "expected '{}' to be copied", name);
        }
        assert!(!dst.join("stale.o").exists(), "'.o' files must not be vendored");

        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&dst);
    }

    #[test]
    fn parses_deps_inline_table() {
        let s = r#"
            [package]
            name = "x"
            entry = "e.vani"

            [deps]
            mathlib = { path = "../math" }
            other = { path = "../other-lib" }
        "#;
        let (_sections, deps) = parse_toml_minimal(s).expect("parses");
        assert_eq!(deps.len(), 2);
        assert_eq!(deps[0].0, "mathlib");
        assert_eq!(deps[0].1, "../math");
        assert_eq!(deps[0].2, None);
        assert_eq!(deps[1].0, "other");
        assert_eq!(deps[1].1, "../other-lib");
        assert_eq!(deps[1].2, None);
    }

    #[test]
    fn parses_deps_with_version_constraint() {
        let s = r#"
            [package]
            name = "x"
            version = "0.2.0"
            entry = "e.vani"

            [deps]
            mathlib = { path = "../math", version = "^1.0" }
            other = { path = "../other-lib" }
        "#;
        let (sections, deps) = parse_toml_minimal(s).expect("parses");
        assert_eq!(sections["package"]["version"], "0.2.0");
        assert_eq!(deps.len(), 2);
        assert_eq!(deps[0].0, "mathlib");
        assert_eq!(deps[0].1, "../math");
        assert_eq!(deps[0].2.as_deref(), Some("^1.0"));
        assert_eq!(deps[1].2, None);
    }

    #[test]
    fn rejects_unknown_key_in_inline_table() {
        let s = r#"
            [package]
            name = "x"
            entry = "e.vani"

            [deps]
            mathlib = { path = "../math", registry = "kosh" }
        "#;
        let err = parse_toml_minimal(s).expect_err("rejects unknown key");
        match err {
            ManifestError::Parse { message, .. } => {
                assert!(message.contains("unrecognised key"), "got: {}", message);
            }
            _ => panic!("expected Parse error, got {:?}", err),
        }
    }

    #[test]
    fn rejects_deps_without_path() {
        let s = r#"
            [package]
            name = "x"
            entry = "e.vani"

            [deps]
            mathlib = { version = "1.0" }
        "#;
        let err = parse_toml_minimal(s).expect_err("rejects missing path");
        match err {
            ManifestError::Parse { message, .. } => {
                assert!(message.contains("path"), "got: {}", message);
            }
            _ => panic!("expected Parse error, got {:?}", err),
        }
    }

    #[test]
    fn parse_version_three_parts() {
        assert_eq!(parse_version("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.0.0"), Some((0, 0, 0)));
        assert_eq!(parse_version("1.2.3-alpha"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn version_satisfies_caret() {
        assert!(version_satisfies((1, 2, 4), "^1.2.3"));
        assert!(version_satisfies((1, 9, 0), "^1.2.3"));
        assert!(!version_satisfies((2, 0, 0), "^1.2.3"));
        assert!(!version_satisfies((1, 2, 2), "^1.2.3"));
        // zero major: ^0.2.3 means >=0.2.3, <0.3.0
        assert!(version_satisfies((0, 2, 5), "^0.2.3"));
        assert!(!version_satisfies((0, 3, 0), "^0.2.3"));
    }

    #[test]
    fn version_satisfies_tilde() {
        assert!(version_satisfies((1, 2, 5), "~1.2.3"));
        assert!(!version_satisfies((1, 3, 0), "~1.2.3"));
        assert!(!version_satisfies((1, 2, 2), "~1.2.3"));
    }

    #[test]
    fn version_satisfies_exact_and_ge() {
        assert!(version_satisfies((1, 2, 3), "=1.2.3"));
        assert!(!version_satisfies((1, 2, 4), "=1.2.3"));
        assert!(version_satisfies((1, 2, 3), "1.2.3"));
        assert!(version_satisfies((2, 0, 0), ">=1.2.3"));
        assert!(version_satisfies((1, 2, 3), ">=1.2.3"));
        assert!(!version_satisfies((1, 2, 2), ">=1.2.3"));
        assert!(version_satisfies((1, 0, 0), "*"));
    }

    #[test]
    fn add_dep_creates_deps_section() {
        let dir = std::env::temp_dir().join(format!(
            "vani-adddep-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mf = dir.join("vani.toml");
        std::fs::write(
            &mf,
            "[package]\nname = \"myapp\"\nversion = \"0.1.0\"\nentry = \"src/main.vani\"\n",
        )
        .unwrap();
        add_dep_to_manifest(&mf, "mathlib", "./vendor/mathlib", Some("^1.0")).unwrap();
        let content = std::fs::read_to_string(&mf).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(content.contains("[deps]"), "should have [deps] section");
        assert!(
            content.contains("mathlib = { path = \"./vendor/mathlib\", version = \"^1.0\" }"),
            "got: {content}"
        );
    }

    #[test]
    fn add_dep_updates_existing_entry() {
        let dir = std::env::temp_dir().join(format!(
            "vani-adddep-upd-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mf = dir.join("vani.toml");
        std::fs::write(
            &mf,
            "[package]\nname = \"myapp\"\nentry = \"src/main.vani\"\n\n[deps]\nmathlib = { path = \"../old\" }\n",
        )
        .unwrap();
        add_dep_to_manifest(&mf, "mathlib", "./vendor/mathlib", Some("^1.2")).unwrap();
        let content = std::fs::read_to_string(&mf).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let count = content.matches("mathlib =").count();
        assert_eq!(count, 1, "should have exactly one mathlib entry, got:\n{content}");
        assert!(
            content.contains("./vendor/mathlib"),
            "should have updated path, got:\n{content}"
        );
    }

    #[test]
    fn remove_dep_removes_from_deps_section() {
        let dir = std::env::temp_dir().join(format!(
            "vani-remove-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mf = dir.join("vani.toml");
        std::fs::write(
            &mf,
            "[package]\nname = \"myapp\"\nentry = \"src/main.vani\"\n\n[deps]\nmathlib = { path = \"./vendor/mathlib\", version = \"^1.0\" }\nparser = { path = \"./vendor/parser\", version = \"^2.0\" }\n",
        )
        .unwrap();
        let found = remove_dep_from_manifest(&mf, "mathlib").unwrap();
        let content = std::fs::read_to_string(&mf).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(found, "should return true for found dep");
        assert!(!content.contains("mathlib"), "should not contain mathlib: {content}");
        assert!(content.contains("parser"), "should still contain parser: {content}");
    }

    #[test]
    fn remove_dep_returns_false_when_not_found() {
        let dir = std::env::temp_dir().join(format!(
            "vani-remove-nf-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mf = dir.join("vani.toml");
        std::fs::write(
            &mf,
            "[package]\nname = \"myapp\"\nentry = \"src/main.vani\"\n",
        )
        .unwrap();
        let found = remove_dep_from_manifest(&mf, "nonexistent").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!found, "should return false for missing dep");
    }

    #[test]
    fn registry_section_cafile_parsed() {
        let s = r#"
            [package]
            name = "myapp"
            entry = "src/main.vani"

            [registry]
            cafile = "/etc/ssl/private/internal-ca.pem"
        "#;
        let (sections, _) = parse_toml_minimal(s).expect("parses");
        assert_eq!(
            sections["registry"]["cafile"],
            "/etc/ssl/private/internal-ca.pem"
        );
    }

    #[test]
    fn registry_section_absent_yields_none_cafile() {
        let s = r#"
            [package]
            name = "myapp"
            entry = "src/main.vani"
        "#;
        let (sections, _) = parse_toml_minimal(s).expect("parses");
        assert!(sections.get("registry").is_none());
    }

    #[test]
    fn dl_template_fallback_when_config_json_unreachable() {
        // With no network / real registry, fetch_registry_dl_template must
        // return the compile-time DEFAULT_DL_TEMPLATE constant.
        let result =
            fetch_registry_dl_template("https://localhost:1/nonexistent-registry");
        assert_eq!(result, DEFAULT_DL_TEMPLATE);
    }

    #[test]
    fn find_manifest_walks_up() {
        let dir = std::env::temp_dir().join(format!(
            "vani-find-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let sub = dir.join("nested/deep");
        std::fs::create_dir_all(&sub).unwrap();
        let mf = dir.join("vani.toml");
        std::fs::write(&mf, "[package]\nname = \"x\"\nentry = \"e.vani\"\n").unwrap();
        let found = find_manifest(&sub).expect("finds via parent walk");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found, mf);
    }
}
