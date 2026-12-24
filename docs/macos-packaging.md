# macOS release packaging

[Русский](ru/macos-packaging.md) · [简体中文](zh-CN/macos-packaging.md)

The release workflow currently uses Linux for the macOS universal package. Windows and Linux remain native. The macOS package contains an actual Rust/Tauri executable for **Intel x86-64 and Apple Silicon ARM64**, not a Linux executable wrapped in an app directory.

Both target binaries are built with the pinned Rust toolchain, locked dependencies and the same digest-pinned cargo-zigbuild SDK image as Verify. The production web frontend is embedded through Tauri’s custom protocol. The packager combines the slices with LLVM lipo, writes bundle identity, version, minimum system version and icon metadata from the Tauri configuration and creates an actual ad-hoc hardened-runtime code signature with the checksum-pinned upstream rcodesign tool. It verifies both architecture slices, code page hashes, metadata and resource hashes, archive contents and executable mode. Verify exercises the packager against the real cross-built Installer. Release repeats validation against optimized binaries before attaching `Yog.Installer_universal.app.tar.gz` to the exact draft. Existing assets are not overwritten; a different existing digest requires explicit investigation.

This is a portable application bundle, **not** a notarized Developer ID distribution or a DMG. Linux can verify its structure and hashes, but cannot demonstrate native Finder launch, Gatekeeper acceptance or runtime behavior on either Mac architecture. A real macOS smoke test remains necessary before asserting that support. See [Tauri's macOS application bundle documentation](https://v2.tauri.app/distribute/macos-application-bundle/) and [rcodesign signing documentation](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign_rcodesign_signing.html).

## Native build and verification fallback

On a Mac with Xcode command line tools, Node.js 22, and the repository's Rust toolchain, use the same checked-out source and Substrate UI dependencies as the release workflow:

```sh
rustup target add x86_64-apple-darwin aarch64-apple-darwin
npm ci
npm run tauri build -- --target universal-apple-darwin --bundles app
```

The native Tauri bundler creates an application under `target/universal-apple-darwin/release/bundle/macos/`. Use the actual bundle with `codesign --verify --deep --strict --verbose=2`, `lipo -archs` on its executable, and launch the app on both architectures. With a cross-built release archive, extract it first, run the same checks, then launch it. For distribution that needs Developer ID or notarization, use the supported Apple signing workflow and appropriate credentials; ad-hoc signing does not provide either. Do not bypass macOS security controls or replace published assets manually. Any fallback publication must follow the exact verified-source release gate.
