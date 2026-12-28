# AkironMux v3

> [!IMPORTANT]
> 当前默认分支（`main` / `v3`）为 **AkironMux v3** 跨平台、跨主机多 Agent 桌面与移动工作台；如需查看 v2 桌面配置管理器请切换至 **`v2`** 分支，旧版实现位于 **`v1`** 分支。

AkironMux v3 是一个面向 **Codex CLI (`codex`)**、**Antigravity CLI (`agy`)** 与 **Pi Agent (`pi`)** 的跨平台、跨主机多 Agent 桌面与移动工作台：

- **桌面端 (`akmux`)**：基于 Rust + **GPUI / GPUI KIT (`0.12.0`)** 构建，采用 **Codex / ChatGPT 极简中性风**（半透明侧栏、浅/深色主题、中英文界面与系统托盘），作为纯 RPC 瘦客户端操控本机、WSL2 与多台远程主机。
- **主机守护进程 (`akmuxd`)**：无头常驻服务，负责本地/WSL/远程主机上的多 Agent 统一接入（Codex `app-server` JSON-RPC、Antigravity `agy` ACP、Pi Agent RPC）、原生历史会话同步与接管、Git Worktree 与多视图 Diff、独立 CEF 158 运行时托管浏览器与 Browser MCP、只读 Workspace Inspection MCP、加强版定时任务、插件/技能/MCP 生态及模型供应商管理。
- **独立浏览器宿主 (`akmux-cef-host`)**：按需下载的独立 Chromium / CEF 158 OSR 与 Chrome Runtime 宿主进程（不绑定系统浏览器、无需 `steam-run`），支持侧栏实时渲染、页面元素拾取与完整扩展/密码管理。
- **移动端 (`mobile/`)**：基于 **Expo (React Native + TypeScript)**，通过 `Noise_IK_25519_ChaChaPoly_SHA256` 端到端加密直连或零知识中继操控任意主机，并支持零明文加密推送通知。
- **零知识中继 (`akmux-relay`)**：可选自托管的无状态盲中继与不透明推送桥，不持有任何业务解密密钥。

> [!NOTE]
> 在 **设置 → 智能体** 中可按需开启或关闭每个 Agent CLI（Codex / Antigravity / Pi Agent）；未开启的 Agent 不会出现在会话、技能、MCP 或模型供应商管理中。Claude Code 支持已在 v3 中移除（升级旧版 v2 `config.json` 时自动静默保留未知字段以免报错）。

## 界面预览

|                     工作台总览与新建对话                     |                    结构化对话与流式输出                    |
| :----------------------------------------------------------: | :--------------------------------------------------------: |
|              ![工作台总览与新建对话](preview/01.png)              |            ![结构化对话与流式输出](preview/02.png)            |
|                 **时间线与右侧多功能边栏**                  |                       **统一设置中心**                       |
| ![时间线与右侧多功能边栏](preview/03.png) | ![统一设置中心](preview/04.png) |

## 架构总览

```text
Desktop (Rust + GPUI)  ──┐
                         ├── Local IPC / WSL2 Bridge / SSH / Direct E2EE / E2EE Relay ──► akmuxd (Host Daemon)
Mobile (Expo RN + TS)  ──┘        (Noise_IK_25519_ChaChaPoly_SHA256)                       ├── AgentRegistry (Codex / Antigravity / Pi)
                                                                                           ├── SQLite WAL & Native History Sync
                                                                                           ├── Git Worktree, Diff & Code Review
                                                                                           ├── akmux-cef-host (Standalone CEF 158) & Browser MCP
                                                                                           ├── Workspace Inspection MCP (RO)
                                                                                           └── Skills / MCP / Providers / Enhanced Scheduler
```

## 核心特性

1. **双分区工作台、原生历史同步与结构化流式对话**
   - **会话分区（Session Space）**：独立工作目录隔离日常对话、文档与脚本任务，支持分组管理、会话时间线悬浮导航与快速搜索。
   - **项目分区（Project Space）**：绑定代码仓库并显示 Git 分支标签，支持隔离 Git Worktree、行级代码审查与项目别名/Worktree 钩子。
   - **多 Agent 统一交互**：支持 `/` 内置指令、`$` 技能、`@` 文件与 `#` 会话的分词模糊补全；支持流式逐字输出、审批权限实时切换、浮动审批/提问交互卡、排队消息按 `↑` 撤回以及跨应用打开锁定检测。
2. **右侧多功能工作边栏（文件 / 侧边聊天 / 变更 / 终端 / 浏览器）**
   - **内置浏览器**：支持多标签浏览、按需下载独立 CEF 158 运行时、页面元素拾取注入对话、Console/Network 诊断与扩展/密码/历史管理。
   - **文件预览**：可拖拽双栏文件树（支持行号、多语言代码高亮、Markdown 渲染/源码切换与右键菜单）。
   - **代码变更**：支持上一轮 / 未提交 / 未暂存 / 已暂存 / 已提交 / 分支多模式 Diff 审查与单轮变更卡片跳转。
   - **侧边聊天与主机终端**：独立上下文侧边对话（同步审批与流式跟随）以及内置 Nerd Font（Maple Mono NF）的本机/WSL/远程主机交互终端。
3. **加强版定时任务与统一插件生态**
   - **定时任务**：支持新建独立会话或绑定既有会话（`ThreadBound`）定时运行，结合只读 **Workspace Inspection MCP** 汇总多 Agent 会话产出。
   - **插件 / 技能 / MCP 管理**：统一管理本地已安装与在线市场扩展，支持按目标主机与已启用 Agent 定向安装与查看说明。
4. **模型供应商管理与五模式跨主机互联**
   - **模型与供应商**：按主机管理各 Agent 的官方登录与第三方网关/自定义 Catalog、差异预览、AES-256-GCM 加密备份与一键回滚。
   - **跨主机连接与移动端**：支持 **Local IPC**、**WSL2 Bridge**、**SSH Tunnel**、**Direct E2EE（LAN/Tailscale/直连）** 与 **Zero-Knowledge Relay**，提供 60 秒一次性扫码配对（`akmux://pair#offer=...`）、设备即时吊销与零明文加密推送。

## 仓库结构

| 路径                    | 职责                                                                                  |
| ----------------------- | ------------------------------------------------------------------------------------- |
| `crates/akmux-protocol` | 统一领域类型、RPC/Event 信封、`AKMXBRG1` 帧、Noise_IK E2EE、Push 加密与 TS 类型生成器 |
| `crates/akmux-config`   | 原生配置适配器、原子事务、Host Vault 加密与备份回滚                                   |
| `crates/akmux-cef-host` | 独立进程外 CEF 158 OSR 与 Chrome Runtime 浏览器宿主 (`akmux-cef-host`)                |
| `crates/akmux-daemon`   | 无头主机守护进程 (`akmuxd`) 与统一 `AgentRegistry`                                    |
| `crates/akmux-desktop`  | GPUI 跨平台桌面客户端 (`akmux`)                                                       |
| `crates/akmux-relay`    | 无状态零知识 E2EE 盲中继 (`akmux-relay`)                                              |
| `mobile/`               | Expo（React Native + TypeScript）iOS/Android 移动端客户端与 E2EE SDK                  |
| `deploy/relay/`         | 自托管 `akmux-relay` Dockerfile 与 systemd 服务单元                                   |
| `docs/adr/`             | 架构决策记录（ADR）                                                                   |

## 安装与快速开始

### 1. 下载预编译版本

前往 [GitHub Releases](https://github.com/pomeluce/akiron-mux/releases) 下载对应平台产物（均已内置 `akmux`、`akmuxd` 与 `akmux-cef-host`）：

- **Linux (`x86_64` / `aarch64`)**：`.deb` 安装包或 `.tar.gz` 便携包（同时包含 `akmux-relay`）
- **macOS (`arm64` / `x86_64`)**：`.dmg` 镜像或 `.tar.gz` 压缩包（`AkironMux.app`）
- **Windows (`x86_64`)**：`-setup.exe` 安装向导或 `.zip` 便携包（内含 Linux `wsl-bin/` 守护进程二进制）

### 2. 使用 Nix（推荐）

```bash
# 进入开发环境（含 Nightly Rust、pnpm 及 Linux/NixOS 图形与浏览器运行时库）
nix develop

# 构建桌面端（含 akmux/akmuxd/akmux-cef-host/akmux-relay）、单独守护进程与中继
nix build .#akmux
nix build .#akmuxd
nix build .#akmux-relay
```

在 NixOS / Home Manager 中启用 `akmuxd` 用户守护进程服务：

```nix
{ inputs, ... }: {
  imports = [ inputs.akmux.homeManagerModules.akmuxd ];
  services.akmuxd = {
    enable = true;
    listenE2ee = "0.0.0.0:48291";
    advertiseEndpoints = [ "ws://100.64.0.10:48291" ];
    # relayUrl = "wss://relay.example.com"; # 可选零知识中继
  };
}
```

### 3. 使用 Cargo（Rust Nightly）

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --no-default-features
cargo test -p akmux-desktop --features gui

# 单独启动本机/WSL 守护进程（无托盘模式，可选开启 Direct E2EE 端口便于跨主机/WSL 联调）
cargo run -p akmux-daemon -- serve --no-tray
cargo run -p akmux-daemon -- serve --no-tray --listen-e2ee 0.0.0.0:48291

# 查看守护进程状态或测试 stdio 桥接模式
cargo run -p akmux-daemon -- status
cargo run -p akmux-daemon -- bridge-stdio

# 启动桌面客户端（Linux/macOS 会自动拉起同目录 akmuxd）
cargo run -p akmux-desktop --features gui
```

### 4. 自托管零知识中继 (`akmux-relay`)

```bash
cargo run -p akmux-relay -- --bind 0.0.0.0:48292
# 或使用 Docker：
docker build -f deploy/relay/Dockerfile -t akmux-relay .
docker run -p 48292:48292 akmux-relay
```

### 5. Expo 移动端 (`mobile/`)

```bash
cd mobile
pnpm install --frozen-lockfile
pnpm run typecheck
pnpm test        # 含 Rust ↔ TS 跨语言 Noise_IK 与零明文 Push 黄金向量校验
pnpm exec expo start
```

在桌面端打开 **设置 → 连接 → 生成配对二维码**，使用 Expo 移动端扫码即可完成 `Noise_IK` 配对。

## 相关文档与许可证

- [GLOSSARY.md](GLOSSARY.md)：核心领域词汇表
- [CONTEXT.md](CONTEXT.md)：权威领域边界约束
- [spec.md](spec.md)：AkironMux v3 规范说明
- [LICENSE](LICENSE)：基于 **GPL-3.0** 协议开源
