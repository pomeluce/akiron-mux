# AkironMux v3 产品与技术规格书

> 状态：已冻结 v3.0 基础架构与 v3.1 桌面端交互重构/Pi Agent/文件查看/Skill 管理规格（2026-12-26）
> 适用范围：跨主机多 Agent 桌面与移动工作台（Codex CLI + Antigravity CLI + Pi CLI）
> 配套文档：[CONTEXT.md](CONTEXT.md)（领域术语表）、[docs/desktop-ui-spec.md](docs/desktop-ui-spec.md)（桌面端逐控件/逐按钮精确规范）、[PLAN.md](PLAN.md)（分阶段总规划、验收标准与可勾选任务清单）
> 本文取代 v2.x“纯本地模型配置管理器”规格；v2 的配置安全引擎（Codex 与 Antigravity 适配器、凭据存储、加密备份、原子应用）完整保留并扩展至 Pi，收纳于本版本整页设置中心，同时继续彻底移除 Claude Code 支持。

---

## 1. 产品定位与核心设计结论

AkironMux v3 是一个以 **Rust + GPUI（`gpui-kit`）桌面端**、**跨平台无头主机守护进程（`akmuxd`）** 与 **Expo（React Native）移动端** 组成的跨主机多 Agent 桌面工作台。

产品在体验上对标 **Codex Desktop / Antigravity Desktop / ChatGPT Desktop** 的结构化对话工作流与极简中性视觉风格，在跨主机、原生会话接管、Worktree 隔离与远程移动互联架构上借鉴 **Paseo / Orca** 的守护进程与端到端加密（E2EE）设计，并将 v2 沉淀的 **Codex / Antigravity 模型供应商管理** 收纳为设置中心中的主机级能力。

### 1.1 已确认的产品与技术决定

| 领域 | 设计决定 |
| :--- | :--- |
| **桌面端技术栈** | Rust + GPUI + `gpui-kit`（仅桌面端使用 GPUI） |
| **移动端技术栈** | Expo（React Native + TypeScript），支持 iOS / Android 原生体验与加密推送 |
| **一等公民 Agent** | **Codex CLI（`codex`）**、**Antigravity CLI（`agy`）** 与 **Pi CLI（`pi`）**；**继续排除 Claude Code**（含会话与供应商管理）；暂不专门适配 OpenCode / Gemini CLI |
| **核心交互范式** | **纯结构化对话流为主**（Markdown 流式输出、思考折叠、工具调用卡片、内联 Diff、结构化审批卡片），不以嵌入式终端模拟器作为 Agent 主界面 |
| **运行架构** | **宿主机守护进程 `akmuxd` + 多端瘦客户端**：本机、WSL2 发行版内部、远程主机均运行同一套 `akmuxd`，会话生命周期独立于客户端窗口 |
| **WSL 支持方式** | Windows 端将每个已安装 WSL2 发行版作为独立 **WSL Host**，在发行版内部运行 Linux 版 `akmuxd`（原生 ext4 性能，不再以 UNC 路径承载实时会话与 Git 工作负载） |
| **远程与移动互联** | 支持 **Local IPC**、**WSL Bridge**、**SSH 隧道**、**端到端加密直连（LAN / Tailscale / WireGuard / 直连地址）** 以及可选自托管 **E2EE 盲中继（`akmux-relay`）** |
| **工作区双分区** | **会话分区（Session Space）**（日常对话/文档/小脚本 + 手动分组与移动）+ **项目分区（Project Space）**（项目目录开发 + Git Worktree + Diff 审查）+ **已发现会话（Discovered Inbox）** |
| **内置浏览器** | 参考 Codex / Paseo / Orca：宿主机托管持久化 Chromium + CDP，面向人工预览/元素标注与 Agent 页面测试/UI 验证双场景；通过帧流在 GPUI 画布与移动端统一渲染，兼容纯 Linux Wayland |
| **编排与自动化** | 统一自动化引擎支持 **A（多步顺序流水线 + 人工审批门控）**、**B（多 Worktree 并行扇出）**、**D（Daemon 托管加强版定时任务：支持独立新建运行与绑定已有会话续跑、自定义提示词/目标、重复规则、跨会话只读汇总 MCP 及 Automations 收件箱）** |
| **供应商与 Skill 管理** | 收纳至**整页切换设置中心**（进入设置时隐藏左侧会话栏，切换为设置导航 +「← 返回应用」），按 Host 分别管理 Codex / Antigravity / Pi 的供应商配置、模型目录、加密备份，以及按已开启 Agent 逐项启停的 **Skill 管理中心** |
| **视觉与交互设计语言** | 严格对标 **Codex / ChatGPT Desktop** 极简中性风：空白新建草稿态、与 CLI `resume` 严格对齐的历史发现、输入标签清洗 + 输出推理/工具聚合折叠、带主机/项目/Worktree/Agent+模型联动弹层与 `/` `@` 指令触发的悬浮 Composer、右侧可折叠检查栏（**文件查看器** / 代码 Diff / 真像素渲染内置浏览器 / 流程编排），详细到每个按钮与配置项见 [docs/desktop-ui-spec.md](docs/desktop-ui-spec.md) |

### 1.2 明确的非目标（v3.0）

- 不再支持 **Claude Code**（移除其适配、历史解析、配置与 UI；读取旧版 `config.json` 时忽略残留字段而不报错）；
- 暂不专门适配 OpenCode、Gemini CLI、Aider 等其他 CLI Agent；
- 不使用 GPUI 构建移动端，不维护与桌面端独立的浏览器 WebUI 主应用；
- 不以 PTY / `xterm` 终端多路复用器作为 Agent 主对话视图；
- 不在 v3.0 实现 n8n/Dify 式的复杂可视化拖拽节点连线画布（流程编排采用声明式模板 + 清晰步骤表单）；
- 不代替用户执行官方 OAuth 登录，不托管多租户云端账号体系，默认无遥测；
- 不自动安装、升级或卸载 `codex` / `agy` CLI。

---

## 2. 核心领域模型

规范术语与中英文对照统一以 [CONTEXT.md](CONTEXT.md) 为准。核心实体关系如下：

```text
Host (Local | WSL | Remote)
 ├── Provider Profiles (Codex | Antigravity)     ← 设置中心按 Host 管理
 ├── Projects (Project Space)
 │    ├── Local Checkout Threads
 │    ├── Worktrees ──> Worktree Threads
 │    └── Browser Sessions (Project / Worktree Scoped)
 ├── Session Groups (Session Space)
 │    └── General Threads (可选独立子目录 + 附件)
 ├── Discovered Inbox (未归类的 Native History)
 ├── Workflow Templates & Workflow Runs (A / B)
 ├── Scheduled Tasks & Automations Inbox (D)
 └── Authorized Device Identities (远程桌面与移动端配对设备)
```

核心不变量：
1. **Host 隔离**：不同 Host（包括同一 Windows 机器上的多个 WSL2 发行版）拥有完全独立的进程、文件系统、Native History、Worktree、Browser Profile、Enabled Agents 与 Provider Profile。
2. **Enabled Agent 准入铁律（对标 Orca / Paseo）**：每台 Host 独立维护 `enabled_agents` 开关（在「设置 → 模型与供应商」中配置）。**只有已开启的 Agent** 才会参与原生历史扫描、侧边栏会话展示、全局搜索、Composer 选型、`/` `@` 指令与 Skill 管理、流程编排、定时任务调度及 Workspace Inspection MCP 汇总；关闭某个 Agent 时立即从上述工作区视图隐去并暂停其定时任务，但绝不删除原生 CLI 文件或元数据，重新开启即可无损恢复。
3. **Thread 归属**：每个 **Thread** 绑定唯一的 `(Host, Agent)`，在同一时刻处于 **Session Space**（可归入一个 **Session Group**）、**Project Space**（归属一个 **Project**，运行于 Local 或某个 **Worktree**）或 **Discovered Inbox** 之一。
4. **非侵入元数据**：分组、别名、置顶、归档、Worktree 关联、Workflow 与定时任务全部保存在 `akmuxd` 的 SQLite 数据库中，绝不修改 Codex、Antigravity 或 Pi 的原生会话历史文件。

---

## 3. 支持平台与能力矩阵

### 3.1 客户端与守护进程矩阵

| 组件 | 支持平台 | 说明 |
| :--- | :--- | :--- |
| **Desktop Client (`akmux`)** | macOS 15+（arm64 / x86_64）<br>Linux（x86_64 / aarch64，Wayland / Niri / X11）<br>Windows 10/11（x86_64） | GPUI + `gpui-kit`；保留 Linux GTK 一体化 / Niri / 系统标题栏适配与中文/English 国际化 |
| **Host Daemon (`akmuxd`)** | macOS / Linux（x86_64, aarch64）/ Windows / WSL2 | 纯 Rust 无头二进制，可由桌面端自动拉起，也可通过 systemd / launchd / SSH 独立常驻 |
| **Mobile Client (`mobile/`)** | iOS 16+ / Android 10+ | Expo（React Native + TypeScript），支持直连 E2EE、中继 E2EE 与加密推送 |
| **E2EE Relay (`akmux-relay`)** | Linux / Docker（可选自托管） | 无状态零知识加密帧转发器，不接触明文业务数据 |

### 3.2 Agent 能力约束

- **Codex CLI（`codex`）**：支持 macOS、Linux、Windows 原生与 WSL2；依赖 `codex app-server` JSON-RPC 能力。
- **Antigravity CLI（`agy`）**：支持 macOS、Linux、WSL2 与 Windows 原生基础探测；企业网关模式遵循 v2 既有约束（Windows 原生不支持企业网关，推荐在 Windows 上通过 **WSL Host** 运行 `agy` 并管理网关配置）；对话驱动依赖 `agy acp`。
- **Pi CLI（`pi`）**：支持 macOS、Linux、WSL2 与 Windows；通过 `pi --mode rpc` 严格 LF JSONL 双向协议驱动（支持 `prompt`、`steer`、`follow_up`、`abort`、`get_available_models`、`set_model`、`set_thinking_level`、`get_commands`、`switch_session`、`fork`），只读扫描 `~/.pi/agent/sessions/`，并管理 `~/.pi/agent/{models.json,auth.json,settings.json}` 与 `~/.agents/skills/` / `~/.pi/agent/skills/`。
- 运行时探测仍遵守 fail-closed 原则：CLI 缺失、版本低于最低要求、或协议握手不兼容时清晰展示原因，不静默降级或破坏原生配置。

---

## 4. 系统与进程架构

### 4.1 总体分层拓扑

```text
┌───────────────────────────── Clients ─────────────────────────────┐
│  akmux Desktop (GPUI + gpui-kit)       akmux Mobile (Expo RN)     │
│  双分区 / 对话流 / Diff / 浏览器画布    Inbox / 对话 / 审批 / Diff  │
│  编排 / 定时任务 / 设置(供应商管理)     实时浏览器观看 / 扫码配对    │
└───────────────────────────────┬───────────────────────────────────┘
                                │ Unified RPC + Binary Stream Multiplex
                                │ (Local IPC | WSL Bridge | SSH | Direct E2EE | E2EE Relay)
┌───────────────────────────────▼───────────────────────────────────┐
│                     akmuxd (Host Daemon)                          │
├─────────────────┬─────────────────┬────────────────┬──────────────┤
│ Agent Drivers   │ Native History  │ Git & Worktree │ Browser Core │
│ - CodexAppSrv   │ - Codex JSONL   │ - worktree add │ - Chromium   │
│ - AgyAcpDriver  │ - Agy brain log │ - setup hooks  │ - CDP Bridge │
│ - Timeline Norm │ - Incremental   │ - diff/commit  │ - MCP Server │
├─────────────────┴─────────────────┼────────────────┴──────────────┤
│ Automation & Workflow Engine      │ Provider Config Core (v2)     │
│ - Sequential Pipeline (A)         │ - Codex Adapter + Catalog     │
│ - Parallel Worktree Fan-out (B)   │ - Antigravity Adapter         │
│ - Cron / Interval Scheduler (D)   │ - Keyring + AES-GCM Backups   │
├───────────────────────────────────┴───────────────────────────────┤
│ Host Storage: akmuxd.db (SQLite) + config.json + Device Keypairs  │
└───────────────────────────────────────────────────────────────────┘
```

### 4.2 Cargo Workspace 与仓库布局

从当前单 crate 重构为多 crate Workspace，确保所有核心业务、网络协议与守护进程逻辑 100% 脱离 GPUI 和 Rust Nightly UI 变动：

```text
akmux/
├── crates/
│   ├── akmux-protocol/     # 跨进程/跨端共享协议、RPC Schema、Noise E2EE 帧定义、Timeline 类型
│   ├── akmux-config/       # 承接 v2 配置引擎（仅保留 Codex + Antigravity 适配器、凭据、加密备份、原子事务）
│   ├── akmux-daemon/       # `akmuxd`：Agent Drivers、历史扫描、Worktree、Browser/CDP、Workflow、Scheduler、传输层
│   ├── akmux-desktop/      # `akmux`：GPUI + gpui-kit 桌面客户端（薄状态投影 + 极简中性风 UI）
│   └── akmux-relay/        # 可选自托管的零知识 E2EE 盲中继二进制
├── mobile/                 # Expo (React Native + TypeScript) 移动端工程与协议 SDK
├── packaging/              # Windows / macOS / Linux / Nix 打包脚本
├── CONTEXT.md              # 领域术语表
└── spec.md                 # 本规格书
```

### 4.3 守护进程生命周期管理

- **Local Host**：桌面端启动时检测用户私有 IPC 端点；若 `akmuxd` 未运行则自动以 detached 后台模式拉起。关闭桌面窗口默认**不终止** `akmuxd`（保证长任务、Worktree 构建与定时任务继续运行），设置中提供“退出时停止本机守护进程”选项。
- **WSL Host（Windows）**：桌面端发现已安装且处于 Running（或用户主动选中启动）的 WSL2 发行版后，校验发行版内 `~/.local/share/akmux/bin/akmuxd` 版本（与桌面端内置或随包分发的 Linux `akmuxd` 二进制哈希一致，不一致时自动部署更新），通过 `wsl.exe` 拉起并在发行版内部运行。
- **Remote Host**：
  - SSH 模式下按需通过 SSH 检查/拉起远端 `akmuxd`；
  - 常驻远程主机（家庭服务器、开发机、云主机）支持安装 systemd user service / launchd / Windows Service 随系统自启。

---

## 5. 跨主机连接、WSL 与端到端加密（E2EE）网络协议

参考 **Paseo** 的 Noise E2EE + 盲中继架构、**Orca** 的二维码配对/控制流与二进制流分离/加密推送机制，以及 AkironMux `v1` 的设备凭证吊销设计，构建统一的五模式传输层。

### 5.1 五种传输模式

| 模式 | 适用场景 | 承载方式 | 安全模型 |
| :--- | :--- | :--- | :--- |
| **1. Local IPC** | 本机桌面端 ↔ 本机 `akmuxd` | Unix Domain Socket（`0600`）/ Windows Named Pipe（当前用户 DACL） | OS 进程与用户权限隔离 |
| **2. WSL Bridge** | Windows 桌面端 ↔ WSL2 内 `akmuxd` | `wsl.exe -d <distro> [-u <user>] --exec ~/.local/share/akmux/bin/akmuxd bridge-stdio`（8 字节魔数 `AKMXBRG1` + 定长三通道帧头，在 WSL 内部桥接至常驻 UDS） | 本机 WSL 边界隔离 + 进程内随机一次性握手令牌 + 二进制 SHA-256 校验部署 |
| **3. SSH Tunnel** | 桌面端 ↔ 远程 Linux/macOS/Windows | `ssh <alias-or-host> akmuxd bridge-stdio`（复用 `~/.ssh/config` 与 ssh-agent） | SSH 传输加密与主机密钥认证，远端零开放端口 |
| **4. Direct E2EE Connection** | 桌面端 / 移动端 ↔ LAN、Tailscale/WireGuard、公网 IP/域名直连主机 | TCP / WebSocket 直连 + 应用层 **Noise E2EE 信封** | 无需公网 CA 证书或自签名证书弹窗，即可实现双向密码学认证与前向保密端到端加密 |
| **5. E2EE Relay** | 桌面端 / 移动端在无直连/无 Tailscale 时的 NAT 穿透 | 客户端与 Host 均主动外连至 `akmux-relay`（WebSocket），内部包裹完全相同的 **Noise E2EE 信封** | 零知识盲转发：中继仅可见 `host_id` 与路由元数据，无法解密任何业务帧 |

**自动连接策略（Direct-First with Relay Fallback）**：客户端针对已配对的 Remote Host 优先并行探测已记录的 Direct 地址（LAN IP、Tailscale IP、直连域名），在超时（如 1.5s）内直连成功则走 Direct E2EE；否则自动无缝回落至配置的 E2EE Relay。

### 5.2 配对与端到端加密握手协议

1. **长期密钥身份**：
   - 每个 `akmuxd` 初始化时生成持久化 X25519 静态密钥对（`host_static_key`）与稳定 `host_id`，私钥以 `0600`（或系统凭据存储）保存在宿主机本地；
   - 每个客户端（Desktop / Mobile）生成自身持久化 X25519 静态密钥对（`device_static_key`），私钥存入 OS Keychain / Credential Manager / Secret Service / Expo SecureStore。
2. **带外配对（Pairing Offer）**：
   - 用户在桌面端或 CLI 触发“添加远程设备/手机配对”，`akmuxd` 生成 **60 秒有效、单次使用** 的 `Pairing Offer`，编码为二维码与 URI：
     ```text
     akmux://pair#offer=<base64url(JSON)>
     ```
   - 载荷放置于 URL Fragment（`#offer=...`），防止经过浏览器或系统链接处理时泄露给第三方服务端。载荷包含：`protocol_version`、`host_id`、`host_display_name`、`host_static_pubkey`、`pairing_token`（高熵单次令牌）、`direct_endpoints[]`（LAN/Tailscale/直连地址）与可选 `relay_url`。
3. **Noise 握手与认证（`Noise_IK_25519_ChaChaPoly_SHA256`）**：
   - 协议 Prologue 固定绑定 ASCII 字节 `"akmux-e2ee/1"`；
   - **首次配对**：客户端已从 Pairing Offer 获知 `host_static_pubkey`，发起 1-RTT `Noise_IK` 握手并在首个加密载荷中提交 `device_name`、`device_platform` 与 `pairing_token`。`akmuxd` 校验令牌有效（且未过期、未使用）后，将 `(device_id, device_static_pubkey)` 写入本地已授权设备表并立即作废 `pairing_token`；
   - **后续重连（Direct 与 Relay 通用）**：直接执行 1-RTT `Noise_IK` 握手，`akmuxd` 查表校验 `device_static_pubkey` 是否已授权且未被吊销，双方派生本次会话的前向保密 `ChaCha20-Poly1305` 对称密钥流；
   - **按设备吊销**：用户可在桌面端“设置 → 主机与远程 → 已授权设备”中一键吊销任意手机或电脑，立即踢下线并拒绝后续握手。

### 5.3 帧多路复用与移动端加密推送

- **控制流与大数据流分离**（借鉴 Orca）：在加密通道内部按通道优先级多路复用：
  - **High Priority Control Channel**：JSON-RPC 请求/响应、对话发送、停止/取消、**Approval Request** 审批响应；
  - **Normal Event Channel**：Timeline 流式增量事件、Host 状态心跳；
  - **Low Priority Binary Stream Channel**：内置浏览器屏幕帧（JPEG/WebP）、大体积 Diff 与附件传输。浏览器高帧率画面在弱网下自动丢帧降质，绝不阻塞审批按钮或中止指令。
- **零明文移动推送（Encrypted Push via Stateless Push Bridge）**：由于宿主机 `akmuxd` 无法直接持有移动 App 的 APNs / FCM 签名私钥，移动推送采用 **可选（Opt-in）无状态 Push Bridge**（可随 `akmux-relay` 自托管或接入官方无状态转发端点）：`akmuxd` 先使用由配对密钥经 HKDF 派生的 `push_enc_key` 在本地加密通知摘要，仅向 Push Bridge 发送 `{ device_push_token, ciphertext_blob }`，由移动端在设备本地解密展示；Push Bridge 与 APNs / FCM 全程不可见代码路径、提示词或回复明文。未配置 Push Bridge 时，移动端在线期间仍通过主 E2EE 通道实时接收全部提醒。

---

## 6. Agent 协议层、统一时间线与原生历史发现

### 6.1 双 Agent 结构化驱动契约

所有 Agent 均通过 `akmuxd` 内的统一 `AgentDriver` trait 驱动，屏蔽底层 CLI 协议差异：

```text
trait AgentDriver:
  detect_capabilities(host) -> AgentCapability
  start_thread(req) -> DriverSessionHandle
  resume_thread(native_session_id, cwd, options) -> DriverSessionHandle
  send_turn(handle, input, attachments)
  cancel_turn(handle)
  respond_approval(handle, approval_id, decision)
  subscribe_events(handle) -> Stream<CanonicalTimelineEvent>
```

#### 1. Codex CLI Driver（`codex app-server`）
- **运行协议**：由 `akmuxd` 拉起长生命周期或按需复用的 `codex app-server --listen stdio://`（按行分隔 JSON-RPC，注意服务端返回与通知会省略 `"jsonrpc": "2.0"` 并附带 `emittedAtMs`，解析器须容忍），直接利用官方桌面端同款原语：`initialize`/`initialized`、`thread/start`、`thread/resume`、`thread/fork`、`thread/list`、`turn/start`、`turn/steer`、`turn/interrupt`；
- **事件映射**：将 `codex app-server` 的服务端通知（`item/reasoning/textDelta`、`item/reasoning/summaryTextDelta`、`item/agentMessage/delta`、`item/started`/`item/completed`、`item/commandExecution/outputDelta`、`item/fileChange/patchUpdated`、`turn/diff/updated`、`turn/completed`）与服务端审批请求（`item/commandExecution/requestApproval`、`item/fileChange/requestApproval`、`item/permissions/requestApproval`、`item/tool/requestUserInput`、`mcpServer/elicitation/request`）实时转为 Canonical Timeline 事件；
- **原生历史扫描**：增量扫描 `~/.codex/sessions/**/*.jsonl` 与 `~/.codex/session_index.jsonl`（同一 `id` 以最后一条索引记录为准）。沿用 `v1` 验证过的规则：通过 `session_meta.payload.parent_thread_id` 识别 Codex 内部子线程，隐藏独立列表项并将其消息/用量归并至父线程；显式 `forked_from_id`（无 `parent_thread_id`）会话保持为独立历史记录。解析 `session_meta` 首行时必须使用流式 `BufRead::read_line`（避免因内嵌 `base_instructions` 超过 4 KiB 截断丢失元数据）。

#### 2. Antigravity CLI Driver（`agy acp`）
- **运行协议**：由 `akmuxd` 拉起 `agy acp --stdio --disable-telemetry`（标准 Agent Client Protocol，JSON-RPC 2.0 over stdio），完成 `initialize`（协商 `loadSession`、`sessionCapabilities` 与 `mcpCapabilities.http: true`）、`session/new`、`session/load`（恢复上下文并回放历史）、`session/list`、`session/prompt`、`session/cancel`，接收 `session/update`（`agent_thought_chunk`、`agent_message_chunk`、`tool_call`、`tool_call_update`、`session_info_update`、`usage_update`），以及双向 `session/request_permission` 审批处理（注意服务端请求 `id` 可能为 JSON 字符串，`JsonRpcId` 须同时兼容数字与字符串）；
- **原生历史扫描**：只读（`?mode=ro`）查询 `${AGY_HOME:-~/.gemini/antigravity-cli}/conversation_summaries.db` 获取 `conversation_id`、`title`、`workspace_uris`、`last_modified_time` 及 `parent_conversation_id`/`non_top_level` 子会话归并关系，并增量解析 `brain/<uuid>/.system_generated/logs/transcript.jsonl`（遇到 `truncated_fields` 时按需懒读 `transcript_full.jsonl`）；
- **扩展性红利**：ACP 适配层保持标准协议边界，后续若决定新增其他 ACP Agent 仅需增加元数据与发现器，不改动时间线与 UI 层。

#### 3. Pi CLI Driver（`pi --mode rpc`）
- **运行协议**：由 `akmuxd` 拉起长生命周期 `pi --mode rpc`（按严格 LF 分隔 JSONL，不把 `U+2028`/`U+2029` 当帧边界），通过请求 `id` 关联响应；支持 `prompt`（含 `images` 与 `streamingBehavior: steer|followUp`）、`abort`、`get_state`、`get_available_models`、`set_model`、`get_available_thinking_levels`、`set_thinking_level`、`get_commands`、`switch_session`、`fork`；
- **事件映射**：`message_update`（`text_delta`、`thinking_delta`、`toolcall_*`）映射为增量流事件，`tool_execution_start/update/end` 映射为 `ToolCall`，以 `agent_settled`（而非可能继续自动重试/压缩的 `agent_end`）作为主 Turn 结束信号；
- **原生历史扫描**：只读扫描 `~/.pi/agent/sessions/--<path>--/*.jsonl`，顺 `parentId` 重建 active leaf 分支并过滤无真实用户消息的空会话；仅展示与 `pi --resume` 对齐的顶层用户会话。

#### 4. 原生历史严格对齐 `resume` 与时间线清洗规则（v3.1 补强）
- **严格过滤子会话**：Codex 优先只读 `state_5.sqlite`（`archived=0 AND has_user_event=1` 且排除 `subagent` / `attached_thread_parent_id`），Antigravity 将 `conversation_summaries.db` 全部行（含 `non_top_level=1` / `parent_conversation_id` / `spawner_conversation_id` / `conversation_parents`）纳入已见排除集防止 `brain/` 回落扫描误抓子会话，Pi 跳过无用户消息的空会话；
- **输入协议标签清洗**：在时间线生成与展示层自动剥离 Antigravity `<USER_REQUEST>`/`<ADDITIONAL_METADATA>`/`<CONTEXT_SUMMARY>` 外壳及 Codex 首条 `# AGENTS.md instructions <INSTRUCTIONS>` / `<environment_context>` 系统注入块；
- **输出过程默认聚合折叠**：连续 `Reasoning` + `ToolCall` + `SubagentRun` 默认合并折叠为单行灰字 `Activity Summary`（点击展开详情，并在设置→通用支持切换展示模式）。

### 6.2 统一时间线模型（Canonical Timeline）、事件序号与附件暂存

客户端（GPUI 桌面端与 Expo 移动端）只消费一套结构化时间线模型，且 TypeScript 类型定义通过代码生成工具（如 `ts-rs` / JSON Schema codegen）由 `akmux-protocol` 自动产出并受 CI 校验，杜绝双端手写类型漂移：

```text
Thread
 └── Turn[] (turn_id, status: Queued | Running | WaitingApproval | Completed | Cancelled | Failed)
      └── TimelineItem[]
           ├── UserMessage      { text, attachments[], browser_annotations[] }
           ├── Reasoning        { summary, content_markdown, collapsed_by_default }
           ├── AssistantMarkdown{ markdown_chunks }
           ├── ToolCall         { tool_name, kind: Command|FileRead|FileWrite|Search|Mcp|Browser, args, output, status, duration_ms }
           ├── FileDiff         { path, patch_unified, additions, deletions }
           ├── ApprovalRequest  { approval_id, scope, title, command_or_diff, options, resolution }
           ├── SubagentRun      { subagent_id, role, status, summary }
           ├── BrowserSnapshot  { tab_id, url, image_ref, console_errors_count }
           ├── WorkflowStage    { stage_id, title, agent, status, handoff_summary }
           └── SystemNotice     { level: Info|Warning|Error, message }
```

- **单调事件序号与断线增量续传（Event Cursor）**：`akmuxd` 为每个 Host/Thread 分配严格单调递增的 `event_seq` 并写入环形缓存/事件日志；客户端断线重连时携带 `since_seq` 订阅，若增量仍在窗口内直接无损补齐，超出窗口则自动退回拉取最新 Thread Snapshot，避免漏事件或重复全量传输。
- **跨主机附件上传与暂存（Attachment Staging）**：当用户在桌面端或移动端向 WSL Host / Remote Host 的会话拖入或拍摄非宿主机本地文件（PDF、文档、截图等）时，客户端先经 Low-Priority Binary Channel 将附件分片上传至目标 Host 的受控暂存目录（`<host-data>/attachments/<thread-id>/`，带大小上限与 SHA-256 去重），再把宿主机原生路径注入 `UserMessage` 交给 Codex / Antigravity 处理。

### 6.3 幂等恢复、轮次串行队列、生命周期与精准提醒

- **幂等打开（Native Session Key）**：打开任意一条 **Native History** 时，初始仅从索引/JSONL 读取为只读 **Timeline**，不立即拉起 CLI 进程；用户发送追问或点击恢复时，`akmuxd` 以 `(host_id, agent, native_session_id)` 为键保证全主机（跨桌面端与移动端）最多只有一个运行中的 Agent 进程，已存在则直接附着同一句柄。
- **每线程串行轮次队列（Turn Queue）**：每个 **Thread** 同一时刻最多执行 1 个活跃 **Turn**；来自多客户端或会话绑定定时任务的并发提交统一进入 `Turn Queue` 排队（手动并发提交支持取消/排队提示，定时任务自动避让排队），确保底层 CLI 会话上下文不被并发写入破坏。
- **删除/归档与原生历史墓碑（Tombstone）**：在 AkironMux 中“归档”或“删除”一条会话时，只停止其活跃句柄并更新 `akmuxd.db` 元数据，**绝不删除**原生 `~/.codex/sessions` 或 `~/.gemini/antigravity-cli/brain` 文件；删除原生历史条目会写入 `hidden_native_sessions` 墓碑记录，防止下一次增量扫描时复活（设置中提供“恢复已隐藏原生历史”入口）。
- **精准提醒（承接 `v1` 经验）**：
  - **Completion Attention**：仅当主线程 **Turn** 结束且所有内部 `SubagentRun` 均结束时触发完成提醒；子 Agent 结束或进程静默退出不误报；
  - **Interaction Attention**：无论主 Agent 还是子 Agent 发出 **Approval Request** 或等待用户输入，均立即高亮侧边栏红点、弹出桌面通知并触发移动端加密推送。

---

## 7. 界面与功能设计（双分区 + Worktree + 极简中性风）

### 7.1 视觉风格：Codex / ChatGPT 极简中性风

全面切换自 v2 的液态玻璃风格，确立以“**阅读清晰、信息克制、代码高对比**”为核心的视觉设计体系：

| 视觉维度 | 浅色模式（Light） | 深色模式（Dark） |
| :--- | :--- | :--- |
| **侧边栏背景** | `#F9F9F9`（极浅中性灰） | `#171717`（深炭灰） |
| **主画布背景** | `#FFFFFF`（纯白） | `#212121`（柔黑） |
| **悬浮输入区 / 卡片** | `#FFFFFF` + 1px 细描边 `#E5E5E5` + 极轻投影 | `#2A2A2A` + 1px 细描边 `#363636` |
| **主文本 / 次文本** | `#0D0D0D` / `#6E6E6E` | `#ECECEC` / `#9B9B9B` |
| **强调色** | 极简黑白反转主按钮 + 语义色仅用于状态点（绿/黄/红）与 Diff 增删行 | 同左 |
| **材质与动效** | 默认纯实色高对比；保留减少动画（`reduce_motion`）、键盘导航、中文/English 切换与 Linux GTK/Niri/系统标题栏设置 | 同左 |

### 7.2 桌面端三栏布局结构

```text
┌───────────────────┬───────────────────────────────────────┬──────────────────────────┐
│ Host 切换器 [▼]    │ 顶部上下文栏：标题 · 分支/Worktree ·    │ 右侧 Inspector（可折叠）   │
│ [+ 新建] [🔍 ⌘K]  │   +128 -42 · [Diff] [Browser] [⚙]     │ [Diff | 浏览器 | 流程 | 文件]│
│───────────────────│───────────────────────────────────────│──────────────────────────┤
│ 📥 自动化收件箱 (2)│                                       │                          │
│                   │      居中对话阅读列（760–840px）         │  · 虚拟化 Git Diff 审查   │
│ ▾ 会话分区         │                                       │    （行级批注回传 Agent）  │
│   ★ 置顶会话       │   [用户消息胶囊]                       │  · 或：内置浏览器画布      │
│   ▾ 📂 文档处理    │                                       │    （URL/元素拾取/Console）│
│     · 方案评审     │   ▸ 已思考 4s                          │  · 或：Workflow 步骤进度   │
│   ▾ 📂 日常脚本    │   ▸ 执行命令 · git status (0.2s)       │                          │
│     · 日志清洗     │   Markdown 正文与 Tree-sitter 代码块   │                          │
│   ▾ 📂 未分组      │   [审批卡片：允许 / 拒绝 / 始终允许]    │                          │
│                   │                                       │                          │
│ ▾ 项目分区 [按项目]│───────────────────────────────────────│                          │
│   ▾ 📁 akmux      │  ╭─────────────────────────────────╮  │                          │
│     🌿 feat/cdp   │  │ 输入消息、拖入文件或 @上下文...   │  │                          │
│     · 主分支调试   │  │ [Codex ▾][模型/推理][Worktree ▾]│  │                          │
│   ▸ 📁 web-demo   │  │ [📎][🌐标注][⚡流程]        [↑]  │  │                          │
│                   │  ╰─────────────────────────────────╯  │                          │
│ ▸ 已发现会话 (5)   │                                       │                          │
│───────────────────│                                       │                          │
│ ⚙ 设置  ·  主机状态│                                       │                          │
└───────────────────┴───────────────────────────────────────┴──────────────────────────┘
```

### 7.3 会话分区（Session Space）

面向日常对话、文档处理、技术讨论与日常小脚本任务：
- **工作目录隔离**：每个 Host 配置一个 General 根目录（默认 `~/akmux-sessions/`，可在设置修改）。新建日常会话默认在根目录运行，也可一键开启“独立任务子目录”（`~/akmux-sessions/<slug>/`）用于存放脚本输入/输出文档；
- **多模态与文档输入**：Composer 支持选择或拖拽本地/远端文件（Markdown、PDF、CSV、代码、图片等）作为对话上下文；
- **手动分组与管理**：
  - 用户可自由创建、重命名、折叠、排序、删除 **Session Group**（删除分组不会删除其中的会话，会话自动退回“未分组”）；
  - 支持通过**鼠标拖拽**与**右键菜单 / 快捷键“移动到分组…”** 将任意会话在分组之间自由移动；
  - 支持置顶（Pin）、重命名、归档与全文搜索（`Cmd/Ctrl + K`）。

### 7.4 项目分区（Project Space）与 Git Worktree

面向代码仓库与工程项目开发：
- **项目管理**：选择当前 Host 上的目录注册为 **Project**，支持设置显示别名（Alias）、置顶、显示当前分支与脏状态；侧边栏支持在 **按项目分组** 与 **按最近活跃时间** 两种排序视图间一键切换（对标 Codex Desktop）；
- **Local 与 Worktree 双模式**：
  - 在某个项目下发起新 Thread 时，可在 Composer 底部直接切换 **Local（当前主目录）** 或 **Worktree（隔离分支工作树）**；
  - 选择 Worktree 时，由宿主机 `akmuxd` 在托管目录（默认 `~/.akmux/worktrees/<project-id>/<slug>`）自动创建新分支与独立 Git Worktree，并执行项目级 **Setup Hook**（例如复制 `.env`、软链依赖缓存、分配隔离端口环境变量 `AKMUX_PORT`）；
  - 支持 **Local ↔ Worktree 交接**：将 Worktree 改动应用回主工作区、或将主工作区未提交改动迁移到新 Worktree；
- **统一代码审查与 Git 操作**：
  - 右侧 Inspector 的 **Diff 视图** 使用 `gpui-kit` 虚拟化 `DiffState` 展示统一/分栏补丁；
  - 支持在 Diff 任意行添加**行级评审意见**并一键回传给当前 Agent 定向修改（对标 Orca）；
  - 提供一键 **Commit**、**Merge 回基线分支**、**在外部终端/编辑器打开** 与 **清理 Worktree** 操作。

### 7.5 已发现会话（Discovered Inbox）与路径归类确定性规则

所有目录路径在注册与归类前均执行规范化（Canonicalize，解析符号链接并去除尾部分隔符）；**禁止注册与 Session Space 的 General 根目录存在祖先/后代重叠的 Project**。`akmuxd` 后台增量扫描当前 Host 的原生历史后，按确定性优先级分流（已写入 `hidden_native_sessions` 墓碑的条目除外）：
1. `cwd` 命中任意托管 **Worktree** 目录（`~/.akmux/worktrees/<project-id>/...`） → 直接归入对应 `<project-id>`；
2. `cwd` 命中一个或多个已注册 **Project** 目录（或其子目录） → 按**最长规范化路径前缀匹配**归入最具体的 **Project**（兼容 Monorepo 子项目）；
3. `cwd` 命中 **Session Space** 的 General 根目录或其子目录 → 自动归入 **Session Space**（未分组或上次记录的分组）；
4. 其余目录的原生历史 → 归入 **Discovered Inbox**，用户可直接只读查阅、继续对话恢复、一键将该目录提升注册为 **Project**，或将其归类到某个 **Session Group**。

---

## 8. 内置浏览器设计（参考 Codex / Paseo / Orca 并适配 GPUI）

### 8.1 竞品参考与 GPUI 架构权衡

| 参考产品 | 底层实现机制 | 核心可借鉴能力 | 在 GPUI 下的直接约束 |
| :--- | :--- | :--- | :--- |
| **Codex Desktop** | Electron `<webview>` + **CDP（Developer Mode）** | 零配置内置预览、可视化页面元素标注回传、CDP 读取 Console / Storage / CSS / Network | Electron 自带 Chromium；GPUI 不内置浏览器引擎 |
| **Paseo** | Desktop 托管工作区级 Chromium 标签 + Daemon MCP 路由 + **远端/移动端 JPEG 帧流** | 按 Worktree 隔离标签、保留人工登录态 Cookie、Agent 通过 MCP 工具做自检验证、手机端远程看画面 | GPUI 若强用 `gpui-webview`（`wry`），在 **Linux 纯 Wayland（Niri/GNOME）不支持内嵌** 且三端缺乏统一 CDP |
| **Orca** | Playwright / **CDP** 附着持久化 `--remote-debugging-port` 会话 + 后台无头启动 | 持久化 Browser Profile 保留用户登录态、后台运行不抢占 OS 焦点 | 同样依赖 Chromium + CDP |

### 8.2 AkironMux 方案：Host 托管持久化 Chromium + CDP + GPUI 画布流

为同时满足 **① 人工在桌面/手机查看链接与预览开发服**、**② Agent 做页面测试与界面验证**、**③ 完美兼容纯 Linux Wayland（含 Niri）/ macOS / Windows / WSL / Remote**，采用以下统一架构：

1. **浏览器进程由目标 Host 上的 `akmuxd` 托管（含资源回收保护）**：
   - 自动发现宿主机已安装的 Chrome / Chromium / Edge，或提供一键下载独立测试版 Chromium；
   - 以无头/后台模式拉起（`--headless=new --remote-debugging-port=0` + 独立 `--user-data-dir`，并默认设置 `CHROMIUM_SKIP_GOOGLE_SECRETS=1` 避免包装脚本阻塞在同步密钥提示，同时支持 stderr 与 `DevToolsActivePort` 双回退端口探测），避免并行 Agent 抢占操作系统焦点；
   - 按 **Project / Worktree**（或 Session Space 共享配置）维护持久化 **Browser Profile**：用户可在内置浏览器中手动登录测试账号，Cookie 与 LocalStorage 持久保留，供 Agent 后续直接在已登录态下执行页面验证；
   - **空闲回收与并发上限**：设置最大同时活跃 Chromium 实例数（默认 3，可配）与空闲自动休眠 TTL（默认 15 分钟无人工观看且无活跃 Agent 工具调用时自动优雅退出进程，磁盘 Profile 完整保留，下次点击或 MCP 调用时懒加载秒级唤醒），防止多项目并发撑爆内存。
2. **GPUI 与 Expo 客户端统一渲染（零 Z-Order 遮挡、纯 Wayland 原生）**：
   - `akmuxd` 通过 CDP `Page.startScreencast` 获取自适应帧率/质量的视口画面（经 Low-Priority Binary Channel 传输），桌面端直接渲染为 **GPUI 原生图像画布**，Expo 移动端复用同一套画面流；
   - 用户的鼠标移动、点击、滚轮、键盘与剪贴板事件经 CDP `Input.dispatch*` 转发至目标标签页；
   - 当 dev server 运行在 **WSL Host** 或 **Remote Host** 时，浏览器与开发服处于同一 Host，直连 `http://127.0.0.1:<port>` 无需复杂跨域与 Cookie 配置；
   - 同步提供 `akmuxd` 按需本地 HTTP 反向代理（**严格仅监听桌面端 `127.0.0.1` 随机临时端口，禁止绑定 `0.0.0.0`**）与 **“在系统浏览器中打开”** 按钮，满足极重度本地 DevTools 调试需求。
3. **面向人工的交互功能**：
   - 多标签页、地址栏、前进/后退/刷新、视口预设（Desktop / Tablet / Mobile）、URL 快捷书签与 **Worktree 监听端口自动发现**；
   - **可视化元素标注（Element Picker）**：点击页面任意元素，自动提取 DOM Selector、文本、计算样式与局部截图并作为结构化附件注入 Composer；
   - **Console / Network 面板摘要**：实时捕获页面报错与失败请求，一键点击“将错误发给当前 Agent 修复”。
4. **面向 Agent 的闭环测试能力与安全边界（Built-in Browser MCP Server）**：
   - `akmuxd` 内置本地 **Browser MCP Server**，在拉起 Codex / Antigravity 会话时按开关自动注入；
   - 向 Agent 暴露作用域受限（仅限当前 Thread / Worktree 标签）的工具集：`browser_open`、`browser_navigate`、`browser_snapshot`（可访问性树 + 截图）、`browser_click`、`browser_type`、`browser_scroll`、`browser_console_logs`、`browser_network_errors`、`browser_eval`；
   - **Browser MCP 权限与防注入护栏**：在无人值守定时任务或受限模式下，默认将自动导航限定在白名单来源（`localhost` / `127.0.0.1` / `::1` 及项目配置的预览域名），默认关闭任意 JS 执行（`browser_eval` 需显式授权），访问白名单外公网域名须触发 **Approval Request**；
   - Agent 操作期间，用户在右侧面板实时观看执行画面，可随时点击 **“接管操作（Take Control）”** 手动介入后再交还给 Agent。
5. **可插拔视口抽象**：
   - 桌面端保留 `BrowserViewportBackend` 抽象层；默认跨平台统一走 `CdpScreencastViewport`，未来如有需要可在 macOS/Windows 本地只读场景下可选增加 `WryNativeViewport`，但不破坏 Linux Wayland、远程预览与 Agent CDP 能力。

---

## 9. Agent 流程编排（A / B）与定时任务（D）

在 `akmuxd` 内构建统一的 **Automation & Workflow Engine**，将顺序编排、并行扇出与定时调度收敛到同一套持久化状态机。

### 9.1 场景 A：多步顺序流水线（Sequential Pipeline）

- 以声明式 YAML/JSON（辅以简洁图形表单编辑，非连线画布）定义 **Workflow Template**；
- 每个 Stage 可独立配置：执行 **Agent（Codex / Antigravity）**、模型与推理强度、工作区策略（共享同一 Worktree 或新建）、提示词模板与上下文注入变量（如 `{{prev.summary}}`、`{{worktree.diff}}`、`{{browser.console_errors}}`、指定产出文件路径）；
- 支持在任意两个 Stage 之间插入 **Approval Gate（人工审批门控）**：流程执行到 Gate 时暂停并发送 `Interaction Attention`（桌面 + 移动端），用户审查前序方案或 Diff 后可选择“继续下一步 / 编辑提示词重跑本步 / 终止流程”；
- 典型模板示例：`架构规划 [Antigravity] → 人工确认 Gate → Worktree 编码实现 [Codex] → 浏览器自检与 Diff Review [Antigravity] → 定向修复 [Codex]`。

### 9.2 场景 B：多 Worktree 并行扇出（Parallel Fan-Out）

- 支持在单个 **Project** 下从任务清单或拆解结果一次派发 **N 个并行子任务**，每个子任务自动分配独立 **Worktree**、独立分支与隔离端口并发执行；
- 在 Workflow 视图与项目侧边栏汇总展示所有并行子任务的状态、耗时、待审批提示与增删行数；
- 完成后用户可在统一队列中逐个审查 Diff、调用内置浏览器预览各 Worktree 效果、选择性合并或一键清理废弃 Worktree。

### 9.3 场景 D：加强版定时任务（Scheduled Tasks / Automations）

在 Codex / ChatGPT 定时任务（可设置提示词/任务目标、触发时间、是否重复）基础上进行能力增强，由常驻 `akmuxd` 负责持久化计时与执行，**桌面端关闭后依然可靠运行**：

#### 1. 核心配置要素
- **任务内容**：任务标题、**提示词（Prompt）或结构化任务目标（Goal）**、执行 **Agent（Codex / Antigravity）** 及模型/推理参数；
- **时间与重复规则**：
  - 支持 **单次执行（One-shot，不重复）** 与 **重复执行（Recurring）**：每日指定时刻、每周指定星期几、每月指定日期、固定间隔（Interval）或高级 5 字段 Cron 表达式（绑定 Host 本地时区，可选起始/结束日期）；
  - 支持随时 **启用 / 暂停**、修改提示词与时间、以及一键 **“立即试运行（Run Now）”** 验证效果。

#### 2. 两种执行模式（核心增强点）
1. **独立新建模式（Fresh Run Mode）**：
   - 每次触发在目标 **Project**（默认自动创建隔离后台 **Worktree**，严禁无人值守静默污染主工作区）或目标 **Session Group** 下新建独立 **Thread** 或启动一个 **Workflow Run**；
   - 适合每日仓库健康巡检、CI 失败分析、夜间自动重构分支、定时数据拉取脚本等独立任务。
2. **绑定会话续跑模式（Thread-Bound Mode）**：
   - 支持**直接在任意已有会话（会话分区或项目分区均可）的顶部/菜单中挂载一个或多个定时任务**；
   - 每次到达触发时间时，`akmuxd` 通过幂等 **Native Session Key** 恢复该绑定会话上下文，并将定时任务提示词作为**新的一轮（Turn）** 追加到同一会话中执行与输出；
   - **持续上下文整合能力**：用户在两次定时触发之间随时往该会话里手动补充的文字备注、文件附件、截图或临时决定，都会天然保留在会话上下文中，并在下一次定时触发时被自动融合产出（例如：在“日报/周报总结”专用会话里随时记录零散工作事项，每日 18:00 / 每周五 17:00 自动结合这些补充内容与当日/本周全量 Agent 会话产出结构化日报或周报）；
   - **长期运行上下文滚动策略（Context Rollover）**：默认 `KeepContinuous` 持续复用同一会话；同时可选配置 `PeriodicRollover`（如按月或累计轮次达到阈值时，将上期总结作为种子在同分组下开启新一期会话并将定时任务自动迁移绑定至新会话，保留历史跳转链），防止持续运行数月导致单会话上下文无限膨胀；
   - **孤儿任务保护**：归档或删除已绑定定时任务的会话、或移除定时任务关联的 Project 时，UI 明确弹窗提示，且 `akmuxd` 强制自动**暂停**关联定时任务并在 Automations 收件箱标记 `NeedsAttention`，禁止后台反复空跑报错。

#### 3. 内置工作区只读检索能力（Workspace Inspection MCP）
- 为支撑日报/周报总结、跨项目进展梳理、异常巡检等高级定时任务，`akmuxd` 内置只读 **Workspace Inspection MCP Server**（v3.0 作用域限定于**当前 Host** 的数据，不做隐式跨主机联查），并允许在单条定时任务或会话设置中按需授权开启（默认遵循最小权限与时间窗/范围限定）：
  - `akmux_list_threads`：按时间范围、Host、分区（会话/项目）、分组或项目过滤列出 **Threads** 与 **Native History**；
  - `akmux_get_thread_summary`：读取指定会话的标题、修改文件摘要、关键结论与最终输出（自动经脱敏过滤器处理，不返回凭据/密文）；
  - `akmux_list_project_activity`：汇总指定时间窗内各项目的 Git 提交、Worktree 状态与自动化运行记录。
- 由此，定时任务无需脆弱地通过 Shell 暴力解析 `~/.codex/sessions` 原始文件，即可安全、结构化地完成跨会话工作总结与聚合输出。

#### 4. 必须具备的 4 项工程护栏
1. **防重入与活跃会话避让（Concurrency Policy）**：
   - 独立新建模式：上次运行未完成时选择 `Skip`（跳过本次）或 `Queue`（排队等待）；
   - 绑定会话模式：若触发时刻用户**正在该会话中手动进行对话（存在活跃 Turn）**，强制自动进入 `Queue` 排队，待当前手动 Turn 结束后再安全插入定时 Turn，绝不打断或冲突并发写入同一会话。
2. **离线补跑策略（Missed-Run Policy）**：主机休眠/关机错过多次触发后，选择 `Skip`（不补跑）或 `RunOnceOnWake`（唤醒后最多补跑一次，禁止雪崩连发）。
3. **无人值守权限边界（Unattended Policy）**：每条定时任务必须显式选择：
   - `ReadOnly`（仅读与分析/总结报告，允许调用已授权的只读检索 MCP，禁止写文件与执行变更命令）；
   - `WorktreeSandbox`（允许在隔离 Worktree 中修改代码与运行本地测试，禁止 `git push` 等外部副作用）；
   - `PauseOnApproval`（触发敏感操作时挂起运行并推送 `Interaction Attention` 至桌面端与移动端，超时未响应默认安全拒绝）。
4. **超时与预算保护**：单次运行具备最大时长上限，超时自动中止并记录失败诊断。

#### 5. Automations 收件箱与会话内标识
- 侧边栏顶部提供 **Automations 收件箱（Automations Inbox）**，聚合所有定时任务（含独立模式与会话绑定模式）及后台并行任务的运行历史、产出摘要、待审批项与 Worktree Diff；
- 绑定了定时任务的会话在侧边栏与顶栏显示清晰的**定时徽章（Schedule Badge）**与下次触发时间，点击可直接管理或立即触发，产出结果既保留在原会话时间线中，也在收件箱提供快捷跳转入口。

---

## 10. 设置中心与模型供应商管理（保留并精简 v2 引擎）

采用类 ChatGPT / Codex 桌面端的独立设置视图（模态或全屏二级页，左侧分组菜单 + 右侧表单），将 v2 的配置管理无损融入：

### 10.1 设置面板结构

1. **通用（General）**：界面语言（中文 / English）、主题模式（跟随系统 / 浅色 / 深色）、Linux 窗口标题栏样式（一体化 / 系统）、减少动画、全局快捷键、退出时守护进程行为。
2. **主机与远程（Hosts & Remote）**：
   - 本机与 WSL2 发行版自动发现列表（显示 `akmuxd` 运行状态与版本）；
   - 添加/编辑 SSH 主机、Direct E2EE 地址与自托管 E2EE Relay 地址；
   - 生成一次性配对二维码（Pairing Offer）供 Expo 移动端或其他桌面端扫码配对；
   - **已授权设备列表**：查看设备名、平台、最后在线时间，支持一键吊销。
3. **模型与供应商（Models & Providers）**（承接 v2 核心，**移除 Claude Code**）：
   - 顶部提供 **Host 选择器**（默认选中当前活跃 Host）；对远程 Host 的读写均通过已认证 RPC 委托远端 `akmuxd` 在其本地安全执行；
   - **Codex 供应商配置**：
     - 完整保留 v2 契约：管理 `~/.codex/config.toml`、`~/.codex/auth.json` 与物化 `~/.codex/akmux/models.json`；
     - 保持 `model_provider = "akmux"`；官方模式自动恢复备份的官方 `auth.json`；第三方模式支持 `base_url`、API Key 凭据引用与 **Custom Catalog（结构化表单 + Raw JSON 双模式编辑器）**；
   - **Antigravity 供应商配置**：
     - 完整保留 v2 契约：管理 `~/.antigravity/settings.json`（兼容读取旧路径 `~/.gemini/config/config.json`）；
     - 支持官方模式（清除受管 `gateway` 子树）与企业网关模式（`url`、`apiKey`、`wireProtocol: genai | openai`）；
     - 保留管理员配置覆盖、ACP 配置提示与环境变量覆盖（`AGY_LLM_GATEWAY_*`）非侵入检测；Windows 原生主机继续明确提示网关不支持并引导使用 WSL Host；
   - **安全应用与恢复**：完整保留 v2 的保存草稿、显式差异预览、外部变更指纹检测（受管冲突提示 / 非受管合并 / 损坏文件禁止覆盖）、集中加密备份（AES-256-GCM，保留 20 份与锁定快照）、原子替换、写后回读校验与失败自动回滚；
   - **对运行中会话的影响**：应用新供应商配置写入原生文件后对**新启动/重启的 Agent 进程生效**，**不强制杀掉**正在执行 Turn 的活跃会话，并在界面提示受影响的活跃会话数量及“重启空闲进程”入口；
   - **官方 CLI 登录引导**：当检测到官方模式缺少认证文件或登录失效时，不接管 OAuth：对 Local Host / WSL Host 提供一键 **“在系统终端打开并登录”**（拉起系统终端/`wsl.exe` 执行 `codex login` 或 `agy login`），对 Remote Host 提供可一键复制的 `ssh <host> -t codex login` 指引及“重新探测状态”按钮。
4. **工作区与浏览器（Workspace & Browser）**：会话分区默认 General 根目录、Worktree 存放根目录与默认 Setup Hook 模板、Chromium 可执行路径自动探测/指定、默认浏览器视口与端口段。
5. **自动化与通知（Automations & Notifications）**：定时任务默认无人值守权限档位、休眠补跑默认值、桌面系统通知与移动端推送开关。

### 10.2 v2 → v3 配置兼容策略

- `akmux-config` 读取既有 v2 `config.json` 时，保留 Codex 与 Antigravity 的 `profiles`、`active_profile_id` 与 `applied` 记录；
- 对旧配置中存在的 `claude_code` 字段通过 `#[serde(flatten)]` 静默忽略且不再展示、不再写入原生 `~/.claude/settings.json`；
- 既有加密备份索引完整可读，确保从 v2 平滑升级至 v3 不丢失任何 Codex / Antigravity 配置与历史快照。

---

## 11. Expo 移动端客户端设计（参考 Paseo / Orca）

移动端位于仓库 `mobile/` 目录，采用 **Expo（React Native + TypeScript）**，通过与 `akmux-protocol` 严格对齐的 TypeScript RPC/E2EE SDK 连接一个或多个 `akmuxd` 主机。

### 11.1 核心功能模块

1. **多主机与扫码配对**：
   - 扫描桌面端或 CLI 展示的 `akmux://pair#offer=...` 二维码完成 `Noise_IK` 配对；
   - 私钥持久化于 iOS Keychain / Android Keystore（`expo-secure-store`）；
   - 自动按 Direct E2EE（LAN / Tailscale）→ E2EE Relay 顺序连接，顶部胶囊显示当前连接通道与延迟。
2. **移动优先的收件箱与双分区导航**：
   - **收件箱（Inbox）**：置顶聚合所有主机的 **待审批请求（Approval Requests）**、**自动化/定时任务产出** 与 **正在运行的线程**；
   - **会话分区与项目分区**：同步桌面端的全部 **Session Groups**、**Projects**、**Worktrees** 与 **Discovered Inbox**，支持创建新会话、切换分组与恢复历史。
3. **结构化对话、Diff 与审批体验**：
   - 原生渲染 Markdown、折叠思考块、工具调用状态与轻量代码 Diff；
   - 底部常驻结构化审批操作条（允许 / 拒绝 / 补充指令）与文本/系统语音输入；
   - 收到加密推送后点击直达对应 Thread 或审批卡片。
4. **实时内置浏览器观看与轻交互**：
   - 直接订阅宿主机 **Browser Session** 的压缩帧流，随时在手机上查看 Agent 页面验证结果，支持点按/滚动接管交互。

---

## 12. 持久化存储、凭据与安全边界

### 12.1 宿主机数据目录

每个 Host 独立维护本地数据目录（Linux `$XDG_DATA_HOME/akmux/` 与 `$XDG_CONFIG_HOME/akmux/`，macOS `~/Library/Application Support/akmux/`，Windows `%APPDATA%\akmux\`）：
- `akmuxd.db`（SQLite，WAL 模式）：存储 `projects`、`session_groups`、`thread_metadata`（按 `Native Session Key` 索引）、`native_history_index`、`worktrees`、`workflow_templates`、`workflow_runs`、`scheduled_tasks`、`schedule_runs`、`authorized_devices`；
- `config.json`：供应商配置期望状态、应用状态与 UI 偏好（不含任何明文 API Key）；
- `backups/<timestamp>/<host-id>/<agent>/`：集中式配置备份（含密文件使用 AES-256-GCM 加密封装）；
- `host-keypair.json`（`0600` 或系统凭据库）：`akmuxd` 的 Noise X25519 静态密钥；
- `vault.enc`（仅无头 Linux / WSL 主机在无系统 Keyring 时启用）：AES-256-GCM 加密的 **Host Vault**；
- `attachments/<thread-id>/`：跨主机上传的临时附件暂存区（带体积上限与自动清理）；
- `browser-profiles/<scope-id>/`：持久化 Chromium Profile 目录。

### 12.2 安全不变量与无头主机凭据策略

1. **零明文秘密外泄**：API Key、OAuth 文件内容、Noise 私钥与设备令牌严禁写入 `akmuxd.db`、`config.json`、日志、命令行参数、诊断导出、推送明文或 Relay 路由头；
2. **分层凭据存储（含无头 Linux / WSL 明确方案，严格 Fail-Closed）**：
   - **桌面级系统主机（macOS / Windows / 带 Secret Service 的桌面 Linux）**：优先使用 OS 凭据存储（Keychain / Windows Credential Manager / Secret Service）；
   - **无头 Linux 与 WSL2 Host（通常无 D-Bus Secret Service）**：明确提供两种安全合规模式，绝不静默降级为明文落盘：
     - **模式 A（推荐用于 WSL 与常驻无头主机）——Host Vault（`vault.enc`）**：以 AES-256-GCM 加密存储凭据与加密备份主密钥，主密钥来自以下之一：① 用户通过 `akmuxd vault-unlock` / systemd `LoadCredential` / `AKMUX_VAULT_KEY_FILE`（`0600`）显式提供；② 对 WSL Host，可由 Windows 桌面端将其解锁密钥保管在 Windows Credential Manager 中并在建立 WSL Bridge 后自动解锁会话内 Host Vault；
     - **模式 B（无持久化落盘）——客户端代理应用（Client-Brokered Apply）**：桌面端将远程主机的第三方 API Key 存在本机 OS Keychain 中，仅在执行 `Apply Transaction` 时经 E2EE 瞬态传输给远端 `akmuxd` 写入原生受限文件（`0600`），远端 `akmuxd` 自身不持久化该第三方 Key；
   - 若以上安全存储均未就绪，严格 fail-closed 拒绝保存新第三方 Key 并给出可操作引导。
3. **原生文件最小权限**：写入原生 CLI 配置（如 `auth.json`、`settings.json`）在 Unix/WSL 上强制 `0600`/`0700`，Windows 继承当前用户私有权限；
4. **日志与错误统一脱敏**：沿用 v2 的 `redaction` 引擎覆盖命令输出、RPC 错误、Workspace Inspection MCP 摘要与诊断包导出；
5. **E2EE 中继与推送零信任**：任何经由 `akmux-relay` 的帧必须先完成 `Noise_IK` 握手与认证，任何经由 Push Bridge 发往 APNs/FCM 的通知必须本地加密，中继或推送网关被攻破不会泄露历史或实时业务明文。

---

## 13. 设计约束、已知风险与 Phase 0 验证门禁

在全面进入实现前，以下 6 项高风险假设必须通过 **Phase 0 实测验证** 后再冻结细节契约：

| 风险项 | 具体风险说明 | Phase 0 验证目标与缓解策略 |
| :--- | :--- | :--- |
| **1. `codex app-server` 协议演进** | Codex CLI 迭代迅速，`app-server` JSON-RPC 方法名或事件字段可能随版本变化 | 实测本机已安装 `codex` 版本，记录握手与事件抓包样本，并在 Driver 层做版本能力协商与容错反序列化 |
| **2. `agy acp` 历史恢复与策略边界** | 需核验 `agy acp` 对 `session/resume`、本地 `transcript.jsonl` 解析格式以及不同账号计划对 ACP 编排调用的策略约束 | 实测 `agy acp` 全流程与历史文件结构；明确不绕过官方策略限制，不支持的操作在 UI 清晰提示 |
| **3. GPUI 长对话文本选择与 CJK IME** | GPUI 在跨 Markdown 块自由拖选复制、以及 Linux Wayland / Windows 中文输入法候选框定位上历史问题较多 | 基于锁定版本的 `gpui-kit` 编写最小流式聊天 Spike，实测三平台 IME 与复制体验，必要时对消息块提供整块/代码块快捷复制兜底 |
| **4. CDP 帧流浏览器的清晰度与延迟** | 高分屏下 JPEG/WebP 帧流在快速滚动时的锐度与输入延迟需达到“可用且顺手”的阈值 | 实测 `Page.startScreencast` + DPR 缩放 + 自适应帧率/区域更新在 GPUI 中的帧率与 CPU 占用，并保留一键反代在系统浏览器打开 |
| **5. WSL 内嵌 `akmuxd` 拉起与生命周期** | Windows 侧自动部署与连接 WSL 内 `akmuxd` 存在冷启动耗时、默认用户解析、发行版重启断开重连等问题 | 实测 `wsl.exe` 桥接延迟、自动重连与发行版停止时不误唤醒策略（复用 v2 `probe_stopped_wsl` 经验） |
| **6. Nightly Rust 与 `gpui-kit` 版本锁定** | 桌面端强依赖 Rust Nightly 与锁定版本 `gpui-kit` | Workspace 严格隔离：仅 `akmux-desktop` 依赖 `gpui-kit`，确保 `akmux-protocol` / `akmux-config` / `akmux-daemon` 核心可独立快速编译与测试 |

---

## 14. 验收标准与测试策略

### 14.1 单元测试（Rust 无窗口）
- `akmux-protocol`：RPC/Timeline 序列化兼容性、`Noise_IK` 握手/加解密/重放防护/设备吊销、Pairing Offer 编解码与过期校验；
- `akmux-config`：Codex TOML/auth/Custom Catalog、Antigravity gateway patch、外部变更指纹分类、原子应用与失败回滚、加密备份恢复、v2 含 `claude_code` 字段的向后兼容读取；
- `akmux-daemon`：Codex 与 Antigravity 历史增量解析器（含子线程归并）、双分区目录归类规则、Session Group CRUD 与移动、Workflow 状态机（含 Gate 暂停与并行扇出）、Scheduler Cron/防重入/休眠补跑/权限边界策略。

### 14.2 集成测试（Fake Agent + 临时仓库）
- 使用 Fake `codex app-server` 与 Fake `agy acp` 进程验证流式输出、取消、审批往返与幂等恢复；
- 在临时 Git 仓库中验证 Worktree 创建、Setup Hook、并发隔离编辑、Diff 生成、行级批注、Commit/Merge 与清理；
- 验证 Direct E2EE（Loopback）与 E2EE Relay 双链路下的配对、重连、吊销与控制流优先级不被大体积二进制流饿死；
- 验证受控 Headless Chromium（若 CI 可用）的 CDP 导航、截图帧流、Console 捕获与 Browser MCP 工具调用。

### 14.3 客户端与跨平台验收矩阵
- **Desktop（GPUI）**：macOS（arm64/x86_64）、Linux（Ubuntu 24.04 + Wayland/Niri）、Windows 10/11 + WSL2（Ubuntu/Debian）；验证中性风浅/深色主题、中英文切换、中文 IME、双分区切换、分组拖拽与右键移动、Worktree Diff、内置浏览器画布与设置面板供应商切换；
- **Mobile（Expo）**：iOS 与 Android 真机/模拟器扫码配对、Direct E2EE 与 Relay 切换、审批卡片操作、Diff 查看、实时浏览器流观看与加密推送解密。

---

## 15. 分阶段实施路线

详细到每个步骤、小点、需求、实现标准、验证标准、测试标准、可勾选状态以及每阶段末尾强制执行的 `improve-codebase-architecture` 架构检查修复门禁，统一维护于总规划文档 **[PLAN.md](PLAN.md)**。以下为四阶段高层概览：

### Phase 0：高风险技术验证 Spike（门禁阶段）
- 实测本机 `codex app-server` 与 `agy acp` 的协议握手、会话恢复、审批事件与原生历史文件结构；
- 在锁定版本 `gpui-kit` 上验证流式 Markdown、文本选中、CJK IME、`DiffState` 与 CDP 帧流画布性能；
- 验证 Windows → WSL2 内嵌 `akmuxd` 通信桥接原型；
- 产出 Phase 0 验证报告、完成 `improve-codebase-architecture` 阶段审查并冻结协议细节。

### Phase 1：Workspace 重构与单机/WSL 桌面 MVP
- 拆分为 Cargo Workspace，从 `akmux-config` 彻底移除 Claude Code 支持；
- 实现 `akmuxd` 基础框架（Local IPC + WSL Bridge、SQLite 存储、`CodexAppServerDriver`、`AgyAcpDriver`、原生历史扫描与三区归类）；
- 按 Codex/ChatGPT 极简中性风重建 `akmux-desktop`：Host 切换、会话分区（含手动建组/移动/置顶）、项目分区、已发现会话、结构化流式对话与审批卡片；
- 将 v2 供应商管理迁移至桌面端 **设置 → 模型与供应商**；
- 阶段完成后调用 `improve-codebase-architecture` 技能完成代码架构检查、重构优化与回归验证。

### Phase 2：工程闭环（Worktree + 内置浏览器 + 流程编排 A/B + 加强版定时任务 D）
- 项目分区上线 Git Worktree 全生命周期（创建、Setup Hook、端口隔离、Local ↔ Worktree 交接）、右侧虚拟化 Diff 审查（含行级批注与 Commit/Merge）；
- 上线 Host 托管持久化 Chromium + CDP 内置浏览器（GPUI 画布流、元素拾取标注、Console 捕获、本地反代外部打开）及内置 Browser MCP Server；
- 上线只读 Workspace Inspection MCP Server、统一自动化引擎（A 顺序流水线 + 审批门控、B 多 Worktree 并行扇出）及加强版定时任务（独立新建 + 绑定会话续跑 + 活跃会话避让 + Automations 收件箱）；
- 阶段完成后调用 `improve-codebase-architecture` 技能完成代码架构检查、重构优化与回归验证。

### Phase 3：跨主机 E2EE 互联与 Expo 移动端
- 实现 SSH Tunnel、`Noise_IK` Direct E2EE 连接、自托管 `akmux-relay` 盲中继、二维码配对（Pairing Offer）与设备吊销；
- 实现 `mobile/` Expo（React Native）iOS/Android 客户端（多主机切换、收件箱与审批、双分区与对话流、Diff 审查、浏览器实时画面、加密推送通知、定时任务管理）；
- 完成全平台 CI 打包、发布与端到端手工验收矩阵；
- 阶段完成后调用 `improve-codebase-architecture` 技能完成全局架构审查、重构优化与发布验收。
