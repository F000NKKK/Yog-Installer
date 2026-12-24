# macOS 发布打包

[English](../macos-packaging.md) · [Русский](../ru/macos-packaging.md)

目前 macOS 通用包通过 Linux 交叉编译，Windows 和 Linux 仍然原生构建。macOS 包包含面向 **Intel x86-64 和 Apple Silicon ARM64** 的真实 Rust/Tauri 可执行文件，并非装入应用目录的 Linux 二进制文件。

两个架构使用固定版本的 Rust、锁定的依赖和与 Verify 相同的摘要固定的 cargo-zigbuild SDK 镜像。生产前端通过 Tauri custom protocol 嵌入可执行文件。打包器使用 LLVM lipo 合并架构，从 Tauri 配置获取应用标识符、版本、最低系统版本和图标，并使用校验过固定 SHA-256 的 rcodesign 创建真实的 hardened runtime ad-hoc 代码签名。两个架构、代码页摘要、元数据与资源摘要、归档内容及可执行权限均经过验证。Verify 对真实交叉编译的 Installer 执行打包验证；Release 对优化后的二进制重复验证，才将 `Yog.Installer_universal.app.tar.gz` 上传至准确的发布草稿。不会覆盖已有资产；若摘要不同，需要单独检查。

这是可移植的应用包，**不是**经过公证的 Developer ID 分发或 DMG。Linux 可以验证结构和摘要，但不能证明 Finder 启动、Gatekeeper 验证或 Mac 上运行正常。声明原生支持前仍需在两个架构上实际测试。参阅 [Tauri 文档](https://v2.tauri.app/distribute/macos-application-bundle/) 和 [rcodesign 文档](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign_rcodesign_signing.html)。

## 原生构建与验证备用方案

在安装 Xcode 命令行工具、Node.js 22 和项目 Rust 工具链的 Mac 上，使用与发布流程相同的提交和 Substrate UI 依赖。

```sh
rustup target add x86_64-apple-darwin aarch64-apple-darwin
npm ci
npm run tauri build -- --target universal-apple-darwin --bundles app
```

原生 Tauri 打包器在 `target/universal-apple-darwin/release/bundle/macos/` 生成应用包。使用 `codesign --verify --deep --strict --verbose=2` 验证应用，使用 `lipo -archs` 检查可执行文件，并在两个 Mac 架构测试启动。对于交叉编译的归档，请先解压，再进行同样的测试。需要 Developer ID 或公证时，使用支持的 Apple 签名流程和相应凭据；ad-hoc 签名不能代替它们。不要绕过 macOS 安全控制，也不要手动替换已发布的资产。备用发布仍须通过精确源提交的发布验证。
