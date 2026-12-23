# Yog Installer — design

Yog Installer installs, updates and removes everything a Yog developer
needs, the way Visual Studio Installer does for Visual Studio: products with
workloads and individual components, live versions, one place that updates
the editor and itself.

## What it manages

| Kind | Examples | Where it goes |
|---|---|---|
| **Products** | Yog IDLE | `~/.yog/products/<id>/<version>` (a launcher entry for the OS) |
| **Build tools** | Rust toolchain and the five targets a `.yog` carries, zig, cargo-zigbuild, the Yog CLI | rustup's and cargo's own places (`~/.cargo`) |
| **Java** | JDK 17, 21, 25 (Temurin) | `~/.yog/jdk/<major>/<version>` |
| **SDKs** | Yog Mod Loader SDK (a release's source, run by its `build.sh`) | `~/.yog/components/<id>/<version>` (existing SDK receipt paths retained) |
| **Game instances** (later) | Fabric 26.2 with the Yog jar of a release | `~/.yog/instances/<loader>-<mc>` |

Everything installed is listed in `~/.yog/components.ydata` (crate
`yog-home`, in Yog-Mod-Loader): id, version, path. Only the Installer
writes it. `yog run`, Yog IDLE and the Installer read it. A machine's own
overrides — our loader checkout, a JDK of its own, the NVIDIA card — go in
`~/.yog/local.toml`, written by hand and never touched by the Installer.

## The channel (catalog)

Catalog entries may carry `localized = { ru = { name = "…" }, "zh-CN" = { name = "…", description = "…" } }`. Display text belongs to the repository defining the product, workload, component or group, not to the Installer. Names are not identities. The UI resolves the current language and falls back to the entry's source text; these values never register or override application translation keys.

The installer embeds only a discovery registry (`catalog/registry.toml`):
the installer itself and approved repository/asset coordinates. Each owning
repository publishes its own schema-1 `installer-catalog.toml` release
asset. Until a repository's next release carries that asset, an immutable
source commit and path provide its bootstrap fragment. IDLE owns the editor
and workloads; the loader repository owns its development components.

System-owned Debian installations use package name, executable and verified
release asset identity supplied by the owning product, rather than a built-in
editor ID. APT selection, installed-state discovery and the update command
all use that product descriptor; separate products cannot claim the same
Debian package identity.

The installer combines all fragments and checks unique identifiers,
dependency references and cycles before atomically updating its last-known-good
resolved catalog. A failed refresh never substitutes a partial graph; an
offline first run has no product definitions until the repository catalogs
are fetched. Versions come from the declared providers, not the installer. Cargo versions carry the registry's published minimum Rust compiler (when declared). The plan checks it against the highest compiler selected in that product's Rustup family; a compiler installed for another channel does not satisfy the requirement. Incompatible selections stay editable but installation is blocked before any file or tool changes.

A source is one of:

| `kind` | Versions from | Installed by |
|---|---|---|
| `github` | the repo's releases; an asset per platform | download, unpack into the product's folder |
| `git` | the repo's release tags | the tag's source archive, unpacked |
| `crate` | crates.io | `cargo install --locked <name>@<version>` |
| `rustup` | the toolchain the catalog names | `rustup toolchain install` |
| `rust-targets` | the five `.yog` platforms | `rustup target add` |
| `adoptium` | Adoptium's API, newest of a major | download, unpack |
| `zig` | ziglang.org's index, newest stable | download, unpack |

A Cargo source can declare its executable as
`executable = { name = "tool", version_prefix = "tool " }`.
The installer verifies the executable's reported semantic version, rather than
assuming the executable name from the crate name or accepting a stale receipt.
A Cargo tool uses the Rust channel reachable through its own component
dependencies; unrelated Rust channels no longer influence it. Rustup
components can declare a probe: a fixed `--version` check with an expected
prefix, or a file relative to the installed sysroot. The catalog cannot
supply arbitrary command arguments or escape that sysroot through a path.

## Installer 2.0 architecture

The release target is a repository-owned catalog contract. The installer will
discover products and release descriptors, resolve dependencies from the
selected release, and retain separate installations for active delivery
channels and independently versioned development components. Product cards
follow the newest eligible release in their declared channel; they do not
offer arbitrary older editor builds. Stable and Nightly have separate
identities and update policies; older development SDK and toolchain versions
are independently selectable. Release history is paginated before filtering
by delivery channel, so frequent Nightly releases cannot hide Stable or
previously installed versions needed for repair. A product's manifest, not Installer
code, specifies its components and package identities.

Each completed product modification saves its selection atomically in
`component-ownership.toml`. A component can be removed only when the modified
product owned it and no other installed product needs it. Old installations
without selections conservatively claim the components already installed;
they never lose shared tools as a side effect of another product change.

Repository-owned catalog distribution, executable identity and per-component
Rust dependency resolution are implemented. Source and GitHub archive
components may declare `parallel_versions = true`: newer versions install
without removing the previous archive or its receipt. New source archives
use independent component and version directories; existing receipt paths
remain valid. The Modify window lists published and installed archive versions separately;
a selection can pin multiple versions from the verified release history.
The plan keys downloads by component and version and only removes versions
previously selected by that product and no longer selected by any other.
Legacy selections without pins conservatively protect their installed versions.
Cargo executable components can also declare parallel versions when their
executable and version probe are specified. The installer uses a private
component/version root, verifies the binary before atomically replacing
that root, and checks each receipt separately without global PATH shadowing.
The Adoptium provider can enumerate GA JDK history for a parallel component,
retaining exact release/build identifiers and checksum-bearing archives.
Parallel JDK archives use component/version directories; removal checks the
recorded location against the isolated or legacy JDK root. Detection retains
each valid managed JDK and reports independent system JDKs. The shipped JDK
entries remain single-version until runtime profile selection is integrated.
A parallel Rustup family may declare additional exact stable versions via
`supported_toolchains`. Extra Rust targets and components inherit the selected
compiler version set from that family; overlapping physical toolchain and
extra identities are rejected. The planner runs removals in reverse dependency
order, and Cargo installs use the highest selected compiler in their family.
The shipped Rust entries remain single-version until profile consumers are
integrated and native toolchain operations are verified.
Cargo parallel policy is not enabled for shipped tool entries until product
launch and build selection use these private roots. Development-component version
selection, instance storage, migration, shared ownership and separate channel
packaging have implementation and regression coverage. The 2.0.0 release still
requires integrated profile consumers, native release CI and end-to-end
installation and launch validation.

## Compatibility

A release may carry `yog-release.json`: what it needs of the others
(`{"requires": {"yog.cli": ">=0.47.0"}}`). The Installer reads it with the
release, checks the active versions bound to the selected product (including retained
versions), and reports conflicts before installing anything. A second channel's
newer SDK or CLI cannot satisfy another profile's requirements. Declared metadata
that cannot be read blocks the operation rather than silently bypassing validation.
Release descriptors use the owning repository's HTTPS release asset and its
published SHA-256 digest. A release shared by multiple components can add a
`components` map of entry-specific requirements; common and entry-specific
constraints are conjunctive. For example, an SDK may require Rust while the
same release's debug symbols do not.

## Engine (`yog-installer-core`)

| Module | Job |
|---|---|
| `catalog` | the catalog's types, reading and checking it |
| `platform` | this machine's platform tag (`linux-x86_64`) |
| `http` | GET JSON, downloads with progress, verification, cancellation |
| `releases` | a source's versions |
| `state` | what's installed (components.ydata) and what's newer |
| `selection` | workloads + components chosen → components → changes |
| `compat` | version requirements |
| `install` | one change, per source kind |
| `engine` | a whole plan: download, install, record; progress events |

No file over 800 lines (in practice, under 300).

## App (`src-tauri/`, `src/`)

Visual Studio Installer, piece for piece:

- **Installed / Available** tabs of product cards: name and version, an
  *Update available* note with *Update*, *Modify*, *Launch*, *More* (Repair,
  Uninstall, Release notes), and the progress of a running operation
  (*Downloading and verifying*, *Installing: package N of M*, Pause, Cancel).
- **Modify** window: *Workloads* (cards with checkboxes), *Individual
  components* (search, groups, checkboxes), *Language packs*, *Installation
  locations*; on the right *Installation details* (each workload's included
  and optional parts); at the bottom the location, *Total space required*,
  *Install while downloading / Download all, then install*, and the
  Install/Modify button.
- Self-update first: when a newer Installer is out, it updates itself before
  anything else, like VS Installer.
