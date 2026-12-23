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
