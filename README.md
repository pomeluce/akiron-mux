# AkironMux

> [!IMPORTANT]
> 本仓库当前默认分支（`main` / `v2`）为桌面版重构版本；如需查看旧版实现，请切换至 **`v1`** 分支。

AkironMux 是一个使用 Rust、GPUI 与 GPUI KIT 构建的纯本地桌面配置管理器，用于统一管理 **Antigravity CLI (`agy`)**、**Codex CLI** 与 **Claude Code** 的模型供应配置，支持官方认证与第三方网关切换、差异预览、集中加密备份、原子应用与一键回滚。

## 界面预览

|                 工具配置总览                  |             Antigravity 配置工作台              |
| :-------------------------------------------: | :---------------------------------------------: |
|        ![工具配置总览](preview/01.png)        |    ![Antigravity 配置工作台](preview/02.png)    |
|        **Codex 配置与自定义 Catalog**         |        **Claude Code 模型与 1M 上下文**         |
| ![Codex 配置与自定义 Catalog](preview/03.png) | ![Claude Code 模型与 1M 上下文](preview/04.png) |

## 核心功能

- **多工具统一配置与状态探测**
  - **Antigravity**：支持官方 Google 登录状态同步检测与企业网关模式（`genai` / `openai`），探测管理员策略、ACP 配置与环境变量覆盖风险（注：Windows 原生 `agy` 当前不支持企业网关模式，建议使用 WSL2 目标）。
  - **Codex**：管理 `~/.codex/config.toml`、`auth.json` 与自定义 `models.json` Catalog（支持结构化表单与 JSON 源码双模式）；写入第三方配置时自动备份官方 `auth.json`，切回官方模式自动恢复；`model_providers.akmux.name` 直接使用配置名称。
  - **Claude Code**：管理 `~/.claude/settings.json` 中的 `ANTHROPIC_BASE_URL`、`ANTHROPIC_AUTH_TOKEN` 及 6 项模型覆盖环境变量（`ANTHROPIC_MODEL` 默认模型、`OPUS`、`SONNET`、`HAIKU`、`ANTHROPIC_DEFAULT_FABLE_MODEL`、`CLAUDE_CODE_SUBAGENT_MODEL`），支持每个模型独立开关 **1M 上下文**（自动附加 `[1m]`）。
- **多目标与 WSL2 自动发现**
  - 原生支持 macOS、Linux、Windows。
  - Windows 版自动发现 WSL2 发行版，将每个发行版作为独立目标管理（独立用户、`HOME`、CLI 与配置文件）。
- **安全应用、冲突保护与加密备份**
  - **显式预览与原子写入**：支持保存草稿、差异预览；应用前自动备份、原子替换、写后回读校验，失败自动回滚。
  - **外部变更保护**：精确区分外部受管变更冲突、非受管变更保留与配置文件损坏（损坏时禁止覆盖）。
  - **纯本地零泄密**：主配置仅存储凭据引用与密钥 SHA-256 摘要，真实 API Key 存入系统凭据存储（macOS Keychain / Windows Credential Manager / Linux Secret Service）；含秘密的备份文件使用 AES-256-GCM 加密。
- **桌面体验**
  - 液态玻璃视觉体系，支持跟随系统 / 亮色 / 暗色主题、中英文切换、减少透明度与减少动画；Linux 支持一体化 (GTK) 与系统原生窗口标题栏切换。
  - 内置未保存编辑保护、`Esc` 弹窗确认、已存 Key 固定遮罩占位与通知自动消隐。

## 支持平台

| 平台                         | 说明                                                               |
| ---------------------------- | ------------------------------------------------------------------ |
| macOS 15+                    | Apple Silicon (`aarch64`) / Intel (`x86_64`)                       |
| Linux (`x86_64` / `aarch64`) | Wayland / X11；在 NixOS / GNOME / Niri 等环境下适配 GTK/系统标题栏 |
| Windows 10/11 (`x86_64`)     | 支持 Windows 原生目标及自动发现 WSL2 发行版                        |

## 安装与使用

### 方式一：下载预编译版本

前往 [GitHub Releases](https://github.com/pomeluce/akiron-mux/releases) 下载对应平台的安装包或便携压缩包：

- **Linux (`x86_64`)**：
  - 安装包：`AkironMux-<version>-linux-amd64.deb`（Debian / Ubuntu 可执行 `sudo apt install ./AkironMux-<version>-linux-amd64.deb` 安装，自动注册桌面入口与图标）
  - 便携包：`AkironMux-<version>-linux-x86_64.tar.gz`（解压后执行 `./akmux`，包内同时附带 `.desktop` 与图标资源）
- **macOS (`arm64` / `x86_64`)**：
  - 安装镜像：`AkironMux-<version>-macos-<arch>.dmg`（打开镜像后将 `AkironMux.app` 拖入 `Applications` 即可）
  - 便携包：`AkironMux-<version>-macos-<arch>.tar.gz`（解压后直接运行或拖入应用程序目录 `AkironMux.app`）
- **Windows (`x86_64`)**：
  - 安装程序：`AkironMux-<version>-windows-x86_64-setup.exe`（图形化安装向导，支持创建开始菜单与桌面快捷方式）
  - 便携包：`AkironMux-<version>-windows-x86_64.zip`（解压后直接运行 `akmux.exe`）

### 方式二：通过 Nix 引入（Flake）

无需克隆仓库，直接通过 Nix 运行或安装：

```bash
# 直接运行
nix run github:pomeluce/akiron-mux

# 安装到用户 profile
nix profile install github:pomeluce/akiron-mux
```

在 **NixOS** 或 **Home Manager** 的 `flake.nix` 中引入：

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    akmux.url = "github:pomeluce/akiron-mux";
  };

  outputs =
    {
      self,
      nixpkgs,
      akmux,
      ...
    }:
    {
      # NixOS 示例
      nixosConfigurations.my-host = nixpkgs.lib.nixosSystem {
        system = "x86_64-linux";
        modules = [
          ({ pkgs, ... }: {
            environment.systemPackages = [
              akmux.packages.${pkgs.stdenv.hostPlatform.system}.default
            ];
          })
        ];
      };
    };
}
```

如果需要在 `home.nix`（Home Manager）中引入，将包加入 `home.packages` 即可：

```nix
{ pkgs, inputs, ... }: {
  home.packages = [
    inputs.akmux.packages.${pkgs.stdenv.hostPlatform.system}.default
  ];
}
```

## 开发与构建

> GPUI KIT 0.12 当前需要 **Rust Nightly** 工具链。

### 使用 Nix 开发与构建（推荐）

仓库根目录提供了完整的 [flake.nix](flake.nix)，内置固定版本 nightly Rust 与 Wayland / X11 / Vulkan / OpenGL / Fontconfig 系统依赖（Linux 凭据访问使用纯 Rust Secret Service 实现）：

```bash
# 进入开发环境
nix develop

# 启动桌面 GUI
cargo run

# 运行无窗口核心测试
cargo test --no-default-features

# 运行包含 GUI 模块的完整测试
cargo test --features gui

# 使用 Nix 构建发行产物（输出至 ./result/bin/akmux 与桌面文件）
nix build .#
```

### 使用 Cargo 手动开发与构建

1. 安装仓库 [rust-toolchain.toml](rust-toolchain.toml) 指定的 nightly Rust 工具链（`rustup` 会自动识别并安装对应版本及 `rustfmt`/`clippy` 组件）：

   ```bash
   rustup show active-toolchain || rustup toolchain install nightly-2026-08-14 --component rustfmt clippy
   ```

2. 准备平台系统依赖：
   - **Linux（Ubuntu / Debian 示例）**：

     ```bash
     sudo apt-get update && sudo apt-get install -y \
       pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
       libwayland-dev libx11-dev libxcb1-dev libfontconfig1-dev \
       libfreetype-dev libasound2-dev libvulkan-dev libgl1-mesa-dev
     ```

   - **macOS**：安装 Xcode Command Line Tools（`xcode-select --install`）。
   - **Windows**：安装 Visual Studio C++ 构建工具链（MSVC + Windows SDK）。

3. 常用开发、检查与构建命令：

   ```bash
   cargo fmt --check
   cargo clippy --all-targets --all-features -- -D warnings
   cargo test --no-default-features
   cargo test --features gui
   cargo build --release --features gui
   ```

## 配置路径与安全说明

- **主配置文件**：
  - Linux：`$XDG_CONFIG_HOME/akmux/config.json`（默认 `~/.config/akmux/config.json`）
  - macOS：`~/Library/Application Support/akmux/config.json`
  - Windows：`%APPDATA%\akmux\config.json`
- **备份目录**：`<akmux-config>/backups/<timestamp>/<target>/<tool>/`
- **隐私与网络**：纯本地运行，无后台守护进程，无遥测与云端请求；核心测试使用内存凭据与内存文件系统，不触碰真实用户配置。

## 文档与许可证

- [spec.md](spec.md)：架构设计、能力矩阵与验收标准
- [CONTEXT.md](CONTEXT.md)：领域术语与约束
- [LICENSE](LICENSE)：基于 **GPL-3.0** 协议开源
