# yog-installer-core

Shared Rust engine for Yog Installer; no Tauri or React dependency. See the
[root README](../../README.md), [design](../../docs/design.md), and
[repository catalog contract](../../catalog/README.md).

The core composes repository-owned manifests, resolves provider releases,
detects exact managed and external instances, builds scoped versioned plans
and validates compatibility. It performs download, install, repair, removal,
progress and ownership operations. It exposes a coherent catalog snapshot,
operation reservation and deterministic plan fingerprint to the host app.

```sh
cargo test --locked -p yog-installer-core
cargo clippy --locked -p yog-installer-core --all-targets --all-features -- -D warnings
```

Ignored integration tests are opt-in and may require real public release assets,
provider downloads or isolated toolchain installations. They must use a
temporary test home and never a real user's installation.
