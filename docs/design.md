# Yog Installer — design

Yog Installer installs, updates and removes everything a Yog developer
needs, the way Visual Studio Installer does for Visual Studio: products with
workloads and individual components, live versions, one place that updates
the editor and itself.

## What it manages

| Kind | Examples | Where it goes |
|---|---|---|
| **Products** | Yog IDLE | `~/.yog/products/<id>/<version>` (a launcher entry for the OS) |
| **Build tools** | Rustup families, Zig, Cargo executables | Rustup's own location, global Cargo root for legacy tools, isolated component/version roots for parallel Cargo tools |
| **Java** | Catalog-declared Temurin JDK majors | legacy `~/.yog/jdk/<major>/<version>` or isolated component/version roots |
| **SDKs** | Yog Mod Loader SDK (a release's source, run by its `build.sh`) | `~/.yog/components/<id>/<version>` (existing SDK receipt paths retained) |


Everything installed is listed in `~/.yog/components.ydata` (crate
`yog-home`, in Yog-Mod-Loader): id, version, path. Only the Installer
writes it. `yog run`, Yog IDLE and the Installer read it. A machine's own
overrides — our loader checkout, a JDK of its own, the NVIDIA card — go in
`~/.yog/local.toml`, written by hand and never touched by the Installer.

## The channel (catalog)

See the [repository catalog contract](../catalog/README.md) for the authoring and publication rules.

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
| `rust-targets` | the catalog's declared target list | `rustup target add` |
| `rust-component` | an extra for a declared Rustup family | `rustup component add` and optional read-only probe |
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

### Managed user-profile services

An isolated versioned Cargo component can opt into repository-declared lifecycle
commands. The Installer binds every control invocation to the exact managed
executable and selected product profile, takes the provider's shared maintenance
lock, completes shutdown before installation mutations, and starts/checks the
new service only after the profile selection was committed. Explicit watched
component identities cover supervisors whose workers ship separately. A startup
failure preserves the installed files and committed selection and reports the
service as not ready. See the [service lifecycle contract](../catalog/README.md#optional-managed-service-lifecycle).

## Installer 2.0 architecture

The release target is a repository-owned catalog contract. The Installer discovers
products and release descriptors, resolves dependencies against the selected
profile, and supports separate installations for active delivery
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
remain valid. A GitHub component whose platform assets are all archives may
declare `archive_required_files = ["lib/api.jar"]`. Paths are relative to the
unpacked component root and must name ordinary regular files; absolute paths,
traversal, symbolic links, Windows reparse points and duplicate paths are
rejected. Required files are verified before the staged archive replaces any
existing installation. A managed receipt lacking those files stays visible as
incomplete: reselecting a published exact version schedules repair, while an
unpublished pin must be repaired or explicitly replaced with an available
version before committing a profile. No unrelated Git source archive is
subject to this rule. The Modify window lists published and installed archive versions separately;
a selection can pin multiple versions from the verified release history.
The plan keys downloads by component and version and only removes versions
previously selected by that product and no longer selected by any other.
Legacy selections without pins conservatively protect their installed versions.
External tool paths are recorded only from verified detection; they are not
managed receipts or removal targets. Overrides in `local.toml` remain untouched.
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

## Operation consistency

A refresh publishes one immutable catalog and release snapshot. Every plan
retains that snapshot through detection, validation and execution. Concurrent
refreshes are serialized; a reader never observes a partially refreshed graph.

The preview fingerprint covers the complete catalog, the selected product and
components, resolved versioned changes, asset identities, installed records,
ownership and compatibility metadata. Apply recomputes it under the operation
reservation; stale requests fail before writing the pending journal. The Modify
window stays open and re-plans without dropping selections. A direct APT update
also checks the advertised exact source and version, and preflights published
requirements for that exact version if known. External Debian revisions are
not silently mapped to a GitHub version.

Mutating commands reserve the operation before reading installed state and keep
it until the journal is settled, including errors and cancellation. The final
progress event follows that cleanup. The in-process reservation does not claim
to coordinate independently started Installer processes.

An interrupted operation records the product, selection and download mode in
`pending.ydata` in the Installer cache. On resume, the selection is resolved
again against actual installed receipts and current release metadata. Already
downloaded complete assets are reused only after verification; prior successful
component changes remain in the inventory. See [release readiness](2.0-readiness.md).

## Engine (`yog-installer-core`)

| Module | Job |
|---|---|
| `catalog` | the catalog's types, reading and checking it |
| `platform` | this machine's platform tag (`linux-x86_64`) |
| `http` | GET JSON, downloads with progress, verification, cancellation |
| `releases` | a source's versions |
| `detect` | installed managed receipts and external tools |
| `channel_state` | immutable catalog and release snapshot |
| `ownership` | per-product selection and external binding receipts |
| `versioned` | version-specific planning, compiler selection and shared ownership |
| `operation`, `fingerprint` | exclusive in-process mutation and reviewed-plan identity |
| `selection` | workloads + components chosen → components → changes |
| `compat` | version requirements |
| `install` | one change, per source kind |
| `engine` | a whole plan: download, install, record; progress events |

See the repository's [Craftbook rules](../.agents/rules/craftbook.md) for structure and quality limits.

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

For the Linux-hosted universal macOS release packaging and native fallback, see
[macOS release packaging](macos-packaging.md).

### Product updates and dependency reconciliation

The installed product's **Update** action uses a separate planning intent
from Modify. It re-resolves the exact target release's requirements against
the saved ownership, retains compatible selections, drops incompatible pins
and unavailable optional roots, and selects compatible required instances.
Modify still reports conflicts for explicit pins. New toolchain dependencies
are installed before replacing the product; only managed instances with
recorded exclusive ownership are scheduled for retirement. Unknown legacy
ownership and other products' selections protect their physical files.
The pending operation retains the intent for crash recovery.

For APT, the target profile is planned in advance; missing and isolated
instances are staged before the package manager runs. A compatible
non-isolated installed tool is not unnecessarily replaced. The new ownership
receipt is committed only after the actual expected package and components
are detected. The configured service start and health check run before
retiring obsolete isolated component files, for both ordinary and APT
upgrades. Retirement rechecks recorded ownership, including offline profiles,
and never uses a migrated global Cargo receipt to remove another tool.
A readiness failure keeps the old files and receipts. Cleanup failure does
not undo the new active profile; later operations do not infer deletion
authority just because an old file is no longer claimed.

On a machine without Rust, the dependency order installs Rustup in the
selected Cargo home and its exact compiler channel before installing Cargo
tools. Bootstrap does not change the user's shell PATH; subsequent commands
use the absolute Cargo/Rustup executable paths and the planned toolchain.

The Modify component list is a presentation projection of the product's exact
release compatibility contract. It offers the newest published compatible
minor/patch for every major, with separate preview channels. Explicit Rust
toolchain families, unknown version schemes, and installed or selected exact
versions remain visible. Missing or unsupported installed versions are marked
rather than offered for new installation. Complete provider histories are
retained for exact SDK dependencies and independently pinned versions; the
crates.io source never offers yanked releases.

A profile records automatic optional-version defaults separately from explicit
exact pins and SDK-derived constraints. Upgrade re-resolves only automatic
defaults and derived constraints; Modify retains the chosen versions. An
explicit version checkbox edit or Pin version action fixes that component's
selected versions. Receipts predating automatic provenance retain their exact
pins conservatively; the Installer never guesses whether the user made them.

### Optional GitHub authentication

Public releases remain available without login. The **Connect GitHub account**
action refreshes an explicitly supplied `GITHUB_TOKEN` or an existing GitHub
CLI account whose active credential is verified to reside in the OS keyring.
The Installer does not initiate `gh auth login`, since the official CLI can
fall back to a plain-text file if a secure credential store is unavailable.
Set up the OS credential store first, then authenticate with the official
GitHub CLI externally and verify its credential source before reconnecting.
The Installer checks the installed CLI version and restores the desktop's host
PATH outside the AppImage mount. Common system and per-user executable locations
are searched if the desktop PATH does not include them; no shell profiles are
executed. GitHub CLI 2.46–2.102 uses its named-account status and secure-only
keyring access, which predates automatic refresh. GitHub CLI 2.103 and later
uses structured status and requires `--no-refresh` together with the CLI's
secure-only token option. Unknown major versions, malformed reports, plaintext
fallbacks, expired accounts and inaccessible keyrings never grant authenticated
access. If reauthentication is needed, run `gh auth status --hostname github.com`
in a terminal and follow the official CLI guidance before reconnecting. The
Installer does not create an OAuth application, open a sign-in browser, store
credentials, or automatically sign the user out. No token is written to an
Installer file or returned to the frontend. Authorization is restricted to the
public `api.github.com` HTTPS API and never forwarded across redirects.
See [official CLI documentation](https://cli.github.com/manual/gh_auth_login).

### ZIP file permissions

ZIP file modes are recorded in the central directory, not the local file
headers consumed by a streaming extractor. ZIP installations in both download
modes therefore complete and verify the existing cache file first, then unpack
it with central-directory metadata into the staging directory. Executable
permissions on regular files are preserved on Unix without setting special
privilege bits; ordinary data does not become executable. No second compressed
copy is needed in the Installer's normal path. Tar archives remain streamed.
An incomplete or corrupt ZIP cannot replace an existing installation.
