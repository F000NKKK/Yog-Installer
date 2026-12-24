# Repository catalog contract

The Installer owns discovery, validation, dependency resolution and the trusted
installation backends. Each product repository owns what it publishes. Do not
add its component IDs, versions, workload rules, localized strings, or custom
shell commands to the Installer.

## Registry and fragments

The [registry](registry.toml) has schema 1, an increasing revision, the
Installer's self-update descriptor and a list of approved repository/asset
coordinates. A repository publishes `installer-catalog.toml` as a GitHub
release asset. A bootstrap may name an immutable 40-character commit and
relative file path, used when the latest eligible release does not provide
that asset. Do not use a floating branch as the bootstrap.

A fragment has `schema = 1` and arrays of `[[group]]`, `[[product]]`,
`[[workload]]` and `[[component]]` records. A repository can own only the
records it needs; cross-repository references are resolved when the Installer
composes the complete graph. IDs must be unique; dependencies cannot point
to missing entries or form cycles.

Example (illustrative IDs, not shipped product definitions):

```toml
schema = 1

[[group]]
id = "compiler-tools"
name = "Compilers"
localized = { ru = { name = "Компиляторы" } }

[[component]]
id = "example.compiler"
name = "Rust toolchain"
description = "Compiler for example projects."
group = "compiler-tools"
parallel_versions = true
supported_toolchains = ["1.99.0"]
source = { kind = "rustup", toolchain = "1.100.0" }

[[component]]
id = "example.cli"
name = "Example CLI"
description = "Build command."
group = "compiler-tools"
requires = ["example.compiler"]
parallel_versions = true
source = { kind = "crate", name = "example-cli", executable = { name = "example", version_prefix = "example " } }
```

A product describes its executable, platform asset suffixes and workloads.
An APT-owned stable product may declare `source.system.debian` with package,
asset prefix and tag prefix. A distinct delivery channel must use a distinct
product identity and executable and cannot claim another product's Debian
package. Use `channel = { kind = "stable" }` or
`channel = { kind = "prerelease-prefix", prefix = "nightly-" }` as appropriate.
Product cards follow the newest eligible release in their channel. Workloads
are sets of required, recommended and optional components, not delivery channels.

Component sources and allowed probes are listed in [the design](../docs/design.md).
Parallel versions are opt-in for supported isolated backends and require matching
runtime consumers. Rustup extras follow their declared family; Cargo tools require
an executable identity and a verified version. Provider versions come from that
provider's published data, including Cargo's declared minimum Rust when available.

## Optional managed service lifecycle

A repository-owned component may declare a lifecycle protocol for the versions
that provide it. This is intentionally restricted to **parallel managed Cargo
tools** with an executable identity; no global executable lookup, arbitrary
path, command interpreter, shell expansion or component-specific Installer
logic is allowed. For example, an illustrative isolated component:

```toml
[[component]]
id = "example.cli"
name = "Example CLI"
description = "Owns a per-profile worker supervisor."
group = "compiler-tools"
parallel_versions = true
source = { kind = "crate", name = "example-cli", executable = { name = "example", version_prefix = "example " } }
lifecycle = { versions = ">=1.2.0", executable = "example", stop = ["services", "stop"], start = ["services", "start"], health = ["services", "status", "--json", "--require-ready"], watches = ["example.worker"], start_requires = ["example.worker"] }
```

- `versions` is a mandatory semver constraint so a new manifest does not
  issue service commands to older tools that do not support them.
- `executable` must match the source's declared executable; the Installer
  runs only the exact managed, isolated path and verifies its reported version
  before every lifecycle command. Arguments are literal bounded arrays.
- `stop` is required. It must synchronously disable automatic restart and
  return success only after the scoped service has stopped (including an
  already stopped service). `start` and `health` are optional together;
  health must have a successful exit only when ready.
- `watches` names distinct existing component IDs, not paths or process
  names. A change to a watched selected binding stops and, if configured,
  starts the owning supervisor even if its own version remains the same.
- Optional `start_requires` is a distinct subset of `watches`. The Installer
  skips automatic start and health if any listed binding is absent from the
  target profile; stopping a disrupted service is still required. This permits
  a tool with independent optional workers without making them mandatory.
- The provider receives only the selected product's `YOG_PRODUCT_ID` and the
  actual `YOG_HOME` as Installer-defined scope. Stable and Nightly must use
  distinct product IDs; service runtime state must also be version-specific.
  The provider must acquire the same advisory maintenance file lock
  `$YOG_HOME/maintenance/<product>/service.lock` before auto-starting, and keep
  it through startup. The Installer holds that lock from preflight through
  stop, file and ownership changes, then releases it before explicit startup.
  A crashed lock holder automatically releases the kernel lock; the lock file
  stays. Stop and health commands must work while maintenance is held.
- Stop is before any installation mutation (after successful downloads in
  download-all mode). Failed stop aborts the transaction. Installer stops the
  old selected service version(s) when their profile or files are disrupted;
  relinquished non-active pins can be stopped without removing the files
  shared by another profile. It does not enumerate/kill unrelated processes.
  An ambiguous old profile without exact pins cannot authorize replacing or
  removing service files. Explicitly recorded external executables are never
  lifecycle-controlled, including during selection transitions. A changed
  external watched path restarts its managed owner even at the same version;
  a corrupt managed receipt is never hidden by an external binding.
- Configured startup/health runs only after successful installation and
  profile commit (or an explicit retry of that resolved profile). A failure
  is reported as **installation committed, service not ready**, not a
  successful transaction or claimed rollback. On cancellation/failure before
  commit, already stopped services stay stopped; no speculative restart.
  Control calls are bounded to 60 seconds; a timeout reports unknown outcome.
  A system-managed upgrade stages dependencies without starting or stopping
  services, then stops the profile before the package manager and checks
  readiness only after verified completion and profile commit.

The Installer does not register privileged OS services or invent service
commands. The provider owns supervision, endpoint security, service readiness
and restart semantics. Declare the protocol only alongside a release that
actually implements these guarantees.

Real owner fragments are in [Yog-IDLE](https://github.com/F000NKKK/Yog-IDLE/tree/master/installer)
and [Yog-Mod-Loader](https://github.com/F000NKKK/Yog-Mod-Loader/tree/master/installer).
Each owning repository must keep its catalog and release packaging synchronized.

## Requirements of an exact release

Alongside the catalog, a specific release can publish `yog-release.json`.
Requirements use semantic version constraints and the IDs from the composed
catalog. For example:

```json
{
  "requires": {
    "example.compiler": ">=1.100.0"
  },
  "components": {
    "example.sdk": {
      "requires": { "example.cli": ">=0.60.0" }
    }
  }
}
```

Common and entry-specific requirements are combined, not overridden.
Generate release constraints from the owning
repository's real build requirements, not a second version table. Publish
the manifest and package together, using the official HTTPS GitHub release
asset with GitHub's published SHA-256 digest. The Installer rejects metadata
with missing or incorrect digests, invalid origin or excessive size (1 MiB).
A release without a compatibility descriptor has no declared extra constraints;
a declared but unreadable descriptor is not permission to install.

The product's owning catalog may refine an already-published release by
exact normalized release identity, for example:

```toml
historical_requirements = { "2.9.0" = { requires = { "example.cli" = ">=0.60.0, <0.61.0" } } }
```

The map belongs to the product record; it combines with the original
descriptor and also applies to an older release that had no descriptor.
Use exact release identities (without a leading `v`); timestamped channel
tags remain unchanged. Other repositories may not declare these refinements
for a product they do not publish. New release descriptors must describe
their complete own requirements. Components declared by the exact target
release are required in its installation plan even if optional in a shared
workload. An unpinned isolated component defaults to the newest compatible
version; an explicit pin is never silently replaced.

For an explicit system-managed upgrade, the Installer resolves the target
release and stages only its required component installations. It leaves the
old package, physical versions and profile receipt untouched during staging.
It checks the package and inventory again immediately before the package
manager runs, and replaces the profile only after the exact target and its
components are detected. A necessary in-place update of a shared component
is blocked for explicit handling rather than risking the old package.

## Validation

- Check `cargo test --locked -p yog-installer-core` and strict Clippy/fmt.
- Use `cargo test --locked -p yog-installer-core real_repository_fragments_form_a_valid_catalog -- --ignored`
  to resolve the actual registered manifests.
- Test the owning repository's release asset generation and package identity.
- When enabling a parallel backend, verify actual launch, build, discovery and
  removal of the selected versions, not only catalog parsing.
- Follow the [2.0 readiness checklist](../docs/2.0-readiness.md).

## Independently versioned bundles

A parallel versioned GitHub or Git component may set
`version_scoped_requirements = true`. All its declared dependencies must
support parallel versions. Every selectable release must publish
`yog-release.json` with an entry for the bundle containing an exact
`=major.minor.patch` version for each catalog dependency, rather than a range.

For example, selecting two versions of an illustrative SDK may bind compiler
1.0.0 and 2.0.0, but both may bind analyzer 0.1.0. The planner unions the exact
component instances, installs the analyzer once, and records the selections in
the product's ownership receipt. Compatibility checks verify every selected
bundle, not just the newest one. Removing a bundle does not remove any
instance retained by another selected bundle or product. Derived pins are tracked
separately from independently chosen versions and recalculated on changes, so
obsolete automatically selected instances can be removed without deleting manual
selections. The bundle archive
can contain only its manifest, while dependency binaries occupy the ordinary
shared, version-specific component locations.

Missing metadata or non-exact dependencies reject the plan before any
installation changes. Ordinary product-level compatibility rules still refer
to the active component bindings; the bundle rule does not relax them.

## Release-specific supported components

A product release may additionally declare a `supports` object in its
`yog-release.json`. This is the release's allowlist of optional component
IDs and supported version requirements. Mandatory `requires` are implicitly
supported; both can be specified when a release has a narrower active default
than the versions it can use side by side. For example:

```json
{
  "requires": { "example.cli": ">=1.2.0, <2.0.0" },
  "supports": {
    "example.cli": ">=1.0.0, <2.0.0",
    "example.analyzer": ">=1.1.0, <2.0.0",
    "example.documentation": "*"
  }
}
```

Supported optional entries are not automatically installed. The default
version is selected within its supported range, and explicit out-of-range
or unsupported selections are reported before modification. Every selected
instance is checked, not just the newest version. The special `*` value
allows all provider versions, including prerelease identifiers. Omitting
`supports` retains the historical requirement-only contract; declaring it
makes entries absent from the allowlist unavailable for new selections.

Mandatory components that were selected only because a previous product
release required them are recorded separately from user-selected components.
On a managed product update, the planner recomputes those automatic selections
and their version pins from the target release. New requirements are installed
before the product is replaced; unused old automatic instances are removed
afterward, only if the existing ownership rules permit removal. Independently
pinned and other-profile instances are protected. A system-owned APT upgrade
stages new requirements without deleting existing physical versions before
the package manager has succeeded.
