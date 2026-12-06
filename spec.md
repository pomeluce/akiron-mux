# AkironMux 新版本产品与技术设计

> 状态：设计已确认
> 适用范围：下一代本地模型供应配置管理器
> 本文替换旧版“会话工作台”规格；旧版会话、用量、代理和远程后端设计不属于本版本。

## 1. 设计结论

Akmux 新版本是一个使用 Rust、GPUI 和 GPUI KIT 构建的桌面配置管理器。它只管理 Antigravity CLI、Codex CLI 和 Claude Code 的模型供应配置，让用户在一个 GUI 中为不同执行目标保存、切换、应用和恢复配置。

GUI 写入各 CLI 官方会读取的用户配置文件。用户随后仍然直接在普通终端执行原生 CLI；Akmux 不要求通过自己的启动器运行工具，不修改 Shell 启动文件，也不依靠常驻后台进程注入环境变量。

本版本不保留旧版本的 TUI、会话管理、用量统计、会话历史、代理、远程后端、WebUI、移动端和云端能力。旧版本的代码、数据库和配置不做兼容迁移；用户已有的原生 CLI 配置可以通过只读探测和显式导入进入新配置。

### 1.1 已确认的产品决定

| 领域 | 决定 |
| --- | --- |
| 主入口 | 纯 GPUI 桌面 GUI |
| 管理对象 | 执行目标 × 工具 × 配置 |
| 支持工具 | Antigravity CLI、Codex CLI、Claude Code |
| 执行目标 | macOS/Linux/Windows 原生主机、Windows WSL2 发行版 |
| 配置生效 | 写入官方用户配置文件；下一次 CLI 启动读取 |
| 官方登录 | 用户在各 CLI 中完成；GUI 不实现 OAuth、不启动登录流程 |
| 密钥 | Akmux 主配置只保存凭据引用；应用时写入 CLI 要求的原生文件 |
| 备份 | 集中写入 Akmux 配置目录的 backups 目录 |
| 后台服务 | 无 |
| 网络服务 | 无 |
| 遥测 | 默认无 |
| 视觉 | 液态玻璃语言，按平台能力渐进增强并提供 fallback |

### 1.2 非目标

本版本不实现：

- TUI、Akmux CLI、会话启动或会话恢复；
- Claude/Codex/Antigravity 会话历史和用量统计；
- Claude 代理服务、模型名转换或请求转发；
- WebSocket、远程后端、设备配对、移动端客户端；
- API 供应商余额、套餐、价格和用量同步；
- Antigravity 模型目录维护；
- 自动安装、升级或卸载三种 CLI；
- SSH、容器、远程主机、Android、Web；
- 云端同步、账号系统和默认遥测。

## 2. 术语和核心模型

### 2.1 执行目标

执行目标是一个具有独立用户目录、CLI 安装状态和原生配置文件的环境：

- macOS 原生主机；
- Linux 原生主机；
- Windows 原生主机；
- Windows 上的一个 WSL2 发行版及其默认用户。

每个目标有稳定 ID、显示名称、目标类型、操作系统信息、用户信息、HOME 路径和探测结果。WSL Ubuntu、WSL Debian 即使属于同一台 Windows 主机，也必须是两个独立目标。

### 2.2 工具

支持的工具类型为：

~~~text
Antigravity
Codex
ClaudeCode
~~~

工具适配器负责发现可执行文件、解析版本、定位用户配置、读取外部状态、生成应用计划和验证结果。工具适配器不拥有 GUI 生命周期，也不启动交互式登录。

### 2.3 配置

一个配置是某个工具在某个执行目标上的命名供应方案。配置可以是：

- 官方模式：清除 Akmux 管理的第三方覆盖，让原生 CLI 使用官方登录和默认服务；
- 第三方模式：写入第三方 URL、Key 及该工具所需的模型覆盖或 Catalog。

每个工具/目标可以有多个配置，但同一时刻只有一个当前配置。配置切换是显式操作，不按当前目录、项目或工作区自动切换。

### 2.4 期望状态和应用状态

- 期望状态：Akmux JSON 中保存的当前配置和工具字段。
- 应用状态：目标原生文件实际包含的配置。
- 外部变更：用户或 CLI 在 Akmux 之外修改了原生文件。
- 受管字段：Akmux 明确声明可以写入和清理的字段。
- 非受管字段：Akmux 读取但不修改的字段。
- 生成文件：Akmux 为目标工具生成的 Catalog、状态或辅助文件。

GUI 必须显示期望状态与应用状态是否一致。外部变更不能静默覆盖。

## 3. 支持平台和能力矩阵

### 3.1 首发平台

首发构建和验收平台：

- macOS 15+，Apple Silicon 与 Intel；
- Windows 10/11 64 位；
- Linux x86_64，以 Ubuntu 24.04 作为 CI 和手工验收基线；
- Windows WSL2，多发行版探测。

不承诺 Android、Web、SSH、容器和远程主机。

### 3.2 工具能力

平台是否支持某个工具，由运行时探测结果决定：

- CLI 不存在：显示未安装；
- 版本无法解析：显示需要检查；
- 版本低于适配器最低版本：允许编辑草稿，但禁止应用；
- 配置文件不可解析：显示修复和备份入口，不覆盖原文件；
- 命令超时或返回错误：显示具体目标、命令阶段和脱敏错误。

Google 当前文档将 Antigravity 企业网关的 CLI 支持列为 macOS arm64 和 Linux x86_64；Windows 原生目标当前按不支持企业网关处理（可通过 WSL2 目标管理）。若目标不支持网关，GUI 显示不支持，不写入用户以为会生效的网关配置。Windows 原生 Claude Code 和 Codex CLI 仍独立管理。

## 4. 进程和模块架构

新版本是单一 GPUI GUI 进程加 Rust 配置核心，不保留常驻服务。

~~~text
GPUI Application
├── UI shell and navigation
├── Target discovery
├── Tool adapters
│   ├── Antigravity adapter
│   ├── Codex adapter
│   └── Claude Code adapter
├── Desired-state store
├── Credential-store adapter
├── Apply planner and transaction runner
├── Backup and restore manager
└── Diagnostics and redaction
~~~

### 4.1 GUI 进程

GUI 负责：

- 目标列表和状态刷新；
- 配置增删改、切换和导入；
- Codex Catalog 编辑；
- 应用预览、应用、回滚和备份恢复；
- 非交互探测和用户显式触发的测试；
- Key 掩码、错误展示、语言和视觉设置。

GUI 不负责：

- 修改已经运行的 CLI 进程；
- 代替用户完成浏览器登录；
- 启动后台代理；
- 维持网络连接或远程会话。

### 4.2 子进程调用

需要读取版本、探测状态、刷新路径或测试配置时，GUI 按需启动原生子进程：

- 原生目标直接启动命令；
- WSL 目标通过 wsl.exe -d <发行版> -u <用户> -- <命令> 执行；
- 所有子进程具备超时、取消、工作目录和输出大小限制；
- Key 不作为命令行参数传递；
- stdout、stderr 和错误对象统一脱敏。

官方登录不是 GUI 子进程任务。界面只提示用户进入对应 CLI 执行登录，再点击重新探测。

## 5. 执行目标

### 5.1 原生目标

原生目标使用当前用户的 HOME 和平台默认配置目录。GUI 记录实际探测到的可执行文件和配置路径，不把路径猜测写入应用结果。

### 5.2 WSL 目标发现

Windows GUI 启动和手动刷新时执行发行版发现。发现流程：

1. 调用 WSL 列表命令获取已安装发行版；
2. 读取发行版运行状态和默认用户；
3. 解析默认用户的 HOME；
4. 在该 HOME 中探测三种 CLI 和配置文件；
5. 生成稳定的发行版目标 ID。

只发现和配置已安装的发行版，不创建、安装或升级 WSL。发行版停止不删除目标；发行版被卸载时目标标记为失效；之后重新安装同名发行版视为新目标。

如果默认用户无法解析、目标 HOME 不可写或 CLI 配置实际位于另一个用户目录，目标进入“需要修正”状态，GUI 不写入 root 或猜测用户目录。

### 5.3 目标隔离

每个目标独立保存：

- 工具配置列表和当前配置；
- 原生文件路径；
- Codex Catalog；
- 应用记录；
- 备份索引；
- 外部变更指纹。

目标之间不共享 auth 文件、Catalog 路径或当前状态。Akmux 的主配置可以位于 Windows GUI 的配置目录，但 WSL 目标的生成文件必须物化到 WSL 自己可访问的路径。

## 6. Akmux 持久化配置

### 6.1 文件位置

Akmux 使用操作系统用户配置目录下的独立目录：

- Windows：%APPDATA%/akmux/；
- macOS：~/Library/Application Support/akmux/；
- Linux：$XDG_CONFIG_HOME/akmux/，未设置时使用 ~/.config/akmux/。

WSL 目标由 Windows GUI 管理，期望状态和备份仍归 Windows GUI 的 Akmux 配置目录；目标工具文件和生成 Catalog 物化到 WSL 目标路径。

### 6.2 主配置文件

主文件为：

~~~text
<akmux-config>/config.json
~~~

写入采用临时文件、flush、权限设置和原子替换。示例结构：

~~~json
{
  "schema_version": 1,
  "targets": [
    {
      "id": "wsl:Ubuntu",
      "kind": "wsl",
      "display_name": "WSL Ubuntu",
      "distribution": "Ubuntu",
      "user": "developer",
      "home": "/home/developer",
      "tools": {
        "antigravity": {
          "profiles": [],
          "active_profile_id": null
        },
        "codex": {
          "profiles": [],
          "active_profile_id": null
        },
        "claude_code": {
          "profiles": [],
          "active_profile_id": null
        }
      }
    }
  ],
  "ui": {
    "language": "zh-CN",
    "theme": "system",
    "linux_titlebar": "embedded",
    "reduce_transparency": false,
    "reduce_motion": false
  }
}
~~~

实际 schema 必须允许未来增加字段；未知字段在读写时保留或通过版本迁移处理。主配置不保存 API Key、OAuth token、auth 文件内容或完整认证 JSON。

### 6.3 凭据引用

工具配置中的秘密只保存凭据引用，例如：

~~~json
{
  "credential_ref": "credential://wsl-Ubuntu/codex/profile-third-party"
}
~~~

凭据引用不能单独恢复秘密。完整秘密由操作系统凭据存储管理。

### 6.4 配置导入

首次启动不读取旧 Akmux/ccswitch 数据库，也不复制旧目录。GUI 可以只读探测三种 CLI 的当前原生文件，并提供“导入为新配置”：

- 未经用户确认不写入 Akmux 主配置；
- 未经用户确认不覆盖原生文件；
- 导入创建新的 schema 记录；
- 导入过程不删除旧数据库或旧配置；
- 导入结果明确标记字段来源和未识别字段。

## 7. 凭据和安全

### 7.1 秘密存储

优先使用平台凭据存储：

- Windows Credential Manager；
- macOS Keychain；
- Linux Secret Service/Keyring；
- WSL 由 Windows GUI 通过 Windows 凭据存储保管。

如果目标平台没有可用凭据存储，Akmux 禁止保存新的秘密，不降级到主配置明文。已有 CLI 原生文件可以只读探测，但新的第三方配置必须先解决凭据存储。

### 7.2 原生文件中的秘密

某些 CLI 只接受原生文件中的实际 Key。Akmux 因而可能需要把 Key 物化到：

- Antigravity 的用户 settings；
- Codex 的 auth.json；
- Claude Code 的 settings.json。

这是 CLI 格式的约束。Akmux 自己的主配置、日志、错误、Catalog 和普通应用记录不得保存明文 Key。原生文件在 Unix 上强制设置用户私有读写权限（0600/0700），在 Windows 上继承用户目录的当前用户访问权限。

### 7.3 界面和日志

- GUI 默认只显示掩码、凭据来源和最后更新时间；
- 不提供默认的“复制完整 Key”按钮；
- 日志、崩溃信息、进程输出、差异预览和诊断导出统一脱敏；
- 诊断导出由用户显式触发，去除 Key、认证内容、请求内容和路径中的用户名；
- 不把秘密放入命令行参数、临时文件名或 URL。

## 8. 应用、备份和恢复

### 8.1 应用流程

每个“目标 × 工具”是一个独立原子应用单元：

~~~text
编辑草稿
  -> 保存 Akmux 状态
  -> 读取并解析目标原生文件
  -> 检查外部变更和受管字段冲突
  -> 生成差异预览
  -> 创建集中式备份
  -> 写入临时文件并验证
  -> 原子替换原生文件
  -> 重新读取并验证应用状态
  -> 记录成功应用
~~~

应用期间任何文件写入、解析、权限或验证失败，都恢复该工具上一次成功快照。一个目标的 Codex 应用失败不回滚已经成功应用的 Claude；“应用目标全部变更”只是按工具顺序执行并逐项报告。

### 8.2 外部变更

应用前计算文件指纹并比较上一次应用记录：

- 无外部变更：按计划应用；
- 受管字段被外部修改：要求用户选择导入当前值、覆盖或取消；
- 只有非受管字段变化：合并保留非受管字段；
- 文件损坏或无法解析：只提供备份恢复和手动修复入口。

### 8.3 集中式备份

所有备份集中在：

~~~text
<akmux-config>/backups/<timestamp>/<target-id>/<tool>/
~~~

备份包含本次将修改的原生文件、生成 Catalog、应用前状态和 schema 元数据，不在原文件旁创建 .bak 文件。默认保留最近 20 次快照；用户可以锁定快照，锁定快照不被自动清理。

包含秘密的快照使用可用的 OS 凭据派生加密封装或严格平台权限。无法建立安全保护时，拒绝创建包含秘密的备份并提示用户。备份浏览器默认只显示时间、目标、工具、文件名、摘要和是否含秘密。

### 8.4 恢复

恢复前显示快照内容摘要和将覆盖的文件。恢复也是一个目标 × 工具原子操作：

- 先备份当前状态；
- 校验快照与目标、工具和文件格式匹配；
- 原子恢复；
- 重新探测并更新应用记录；
- 失败时恢复恢复前状态。

## 9. 工具适配器契约

每个适配器实现：

~~~text
detect(target) -> ToolDetection
read_native_state(target) -> NativeState
parse_external_state(native_state) -> ExternalState
plan(profile, target, external_state) -> ApplyPlan
apply(plan) -> ApplyResult
verify(target, expected_state) -> VerificationResult
~~~

适配器只修改自己声明的受管字段。未知字段、非受管字段和用户扩展数据必须保留。

### 9.1 Antigravity CLI

#### 配置路径

默认用户文件：

~~~text
~/.antigravity/settings.json
~~~

若上述默认路径不存在而存在旧路径 `~/.gemini/config/config.json`，适配器可回退读取该旧路径。WSL 使用发行版默认用户的对应 HOME。GUI 以实际探测路径为准。

#### 网关模式

GUI patch 以下字段：

~~~json
{
  "gateway": {
    "enabled": true,
    "url": "https://example.com",
    "apiKey": "<credential material>",
    "wireProtocol": "genai"
  }
}
~~~

wireProtocol 只允许 genai 或 openai。Akmux 首版只管理 URL、API Key 和 wire protocol。CA 证书、额外 headers、模型列表、安全策略、快捷键和其他 settings 字段保留给用户或 CLI。

用户在 agy 中通过 /model 查看供应商模型。Akmux 不请求、缓存、编辑或维护 Antigravity 模型列表。

#### 官方模式

官方配置会删除或禁用 Akmux 管理的 gateway 子树，保留其他字段。用户随后进入 agy CLI 完成 Google 登录。GUI 只检查文件、版本和可见状态，不启动登录。

#### 优先级和覆盖

Antigravity 的管理员文件和环境变量可能覆盖用户 settings。检测到更高优先级来源时：

- 不删除管理员文件；
- 不自动修改用户的 Shell；
- 不声称用户文件是最终生效值；
- 在 GUI 显示来源、最终值来源和可执行修复提示。

Windows 原生目标若探测到当前 agy 不支持网关，网关配置入口显示“不支持”，官方配置仍可按可用能力清理用户网关设置。

### 9.2 Codex CLI

#### 受管文件

~~~text
~/.codex/config.toml
~/.codex/auth.json
~~~

Akmux 永远保持：

~~~toml
model_provider = "akmux"
~~~

非 Akmux provider、用户未管理的 Codex 设置和未知 TOML 字段保留。

#### 官方模式

官方模式写入：

~~~toml
[model_providers.akmux]
name = "OpenAI"
base_url = "https://chatgpt.com/backend-api/codex"
wire_api = "responses"
requires_openai_auth = true
~~~

同时：

- 删除 Akmux 生成的第三方 URL；
- 清除 model_catalog_json 引用；
- 若存在之前切换第三方时锁定的官方 auth.json 备份则自动恢复；否则清理 Akmux 管理的第三方 auth.json 并先集中备份；
- 不生成伪造官方 OAuth 内容；
- 用户如尚未登录可进入 Codex CLI 自己完成官方登录；
- GUI 重新探测后显示认证文件状态。

#### 第三方 Responses API 模式

第三方模式只改变 model_providers.akmux 的供应商部分：

~~~toml
[model_providers.akmux]
name = "<配置名称>"
base_url = "https://provider.example/v1"
wire_api = "responses"
requires_openai_auth = true
~~~

第三方 API Key 写入 Codex 要求的 auth.json。Akmux 主配置只保存凭据引用，应用前备份原生 auth 文件。

普通第三方配置不重命名模型；Codex 继续使用其原生模型名。只有供应商没有 Codex 原生支持的 GPT 模型时才启用自定义 Catalog。

#### Custom Catalog

Catalog 是 GUI 可编辑的数据对象，不是用户必须手动维护的绝对路径。

编辑器继续支持当前能力：

- slug、显示名、描述；
- context window、max context window；
- effective context window percent；
- default reasoning effort、supported reasoning efforts；
- input modalities；
- parallel tool calls；
- verbosity；
- search tool；
- 默认模型标记。

GUI 保存逻辑源并为每个目标生成目标可访问的 Catalog 文件。原生 config.toml 的 model_catalog_json 指向该目标的物化文件：

- 原生主机：使用主机目标可访问的 Akmux 生成路径；
- WSL：将 Catalog 物化到 WSL 目标用户可访问路径，config.toml 引用 WSL 路径；
- 备份和恢复仍由 Windows GUI 的 Akmux 备份目录统一管理。

Catalog 保存前校验字段类型、必填项、枚举值和 JSON/TOML 结构。Catalog 错误禁止应用，但不影响其他工具。

### 9.3 Claude Code

#### 受管文件

~~~text
~/.claude/settings.json
~~~

GUI 只修改 env 中由 Akmux 管理的字段。其他 env 和顶层设置保留。

#### 官方模式

清除以下 Akmux 管理的字段：

~~~text
ANTHROPIC_BASE_URL
ANTHROPIC_AUTH_TOKEN
ANTHROPIC_MODEL
ANTHROPIC_DEFAULT_OPUS_MODEL
ANTHROPIC_DEFAULT_SONNET_MODEL
ANTHROPIC_DEFAULT_HAIKU_MODEL
ANTHROPIC_DEFAULT_FABLE_MODEL
CLAUDE_CODE_SUBAGENT_MODEL
~~~

用户随后进入 Claude Code CLI 自己完成官方登录。GUI 不启动 OAuth，也不生成官方认证文件。

#### 第三方模式

至少写入：

~~~text
ANTHROPIC_BASE_URL
ANTHROPIC_AUTH_TOKEN
~~~

模型覆盖全部可选（均支持独立启用 `1M 上下文` 并自动附加 `[1m]` 后缀）：

~~~text
ANTHROPIC_MODEL
ANTHROPIC_DEFAULT_OPUS_MODEL
ANTHROPIC_DEFAULT_SONNET_MODEL
ANTHROPIC_DEFAULT_HAIKU_MODEL
ANTHROPIC_DEFAULT_FABLE_MODEL
CLAUDE_CODE_SUBAGENT_MODEL
~~~

空值表示交给 Claude Code 或供应商默认值，应用时删除对应字段；不得写入空字符串或保留旧的 Akmux 覆盖。模型值只由 Claude 适配器按字段写入，不实现 Codex Catalog 或 Antigravity 模型列表。

## 10. GUI 信息架构

### 10.1 首屏

首屏先选择执行目标：

~~~text
目标导航
├── macOS 本机
├── Windows 本机
├── WSL Ubuntu
└── WSL Debian

当前目标
├── Antigravity 卡片
├── Codex 卡片
└── Claude Code 卡片
~~~

工具卡片显示：

- CLI 安装和版本；
- 当前配置名称和模式；
- 期望状态/应用状态；
- 认证文件状态；
- 最后应用时间；
- 外部变更或不支持原因；
- 配置、应用、检查、备份入口。

### 10.2 配置编辑

通用编辑器支持：

- 配置名称；
- 官方/第三方模式；
- URL；
- Key 输入、替换和掩码；
- 工具特定字段；
- 保存草稿；
- 差异预览；
- 应用和恢复。

Codex 额外提供 Catalog 编辑器。Antigravity 不提供模型列表编辑器。Claude 为六项模型覆盖提供独立可空字段与 1M 上下文开关。

### 10.3 状态和检查

“检查状态”只执行非交互本地探测：

- CLI 是否存在及版本；
- 配置文件是否可解析；
- 期望字段与原生文件是否一致；
- 官方认证文件是否存在且可识别；
- 登录需要浏览器或交互输入时显示“请进入 CLI 完成”。

Akmux 不发起供应商网络测试请求、不消耗额度。

### 10.4 语言、可访问性和视觉

支持中文和 English。关键错误、路径、版本和“官方登录请进入 CLI”提示完整本地化。

液态玻璃视觉分层：

1. 所有平台：半透明/不透明背景、圆角、边框、层次、渐变高光和统一颜色/间距 token；
2. 支持的平台：窗口级系统材质或 blur；
3. 不支持的平台：高对比度不透明 fallback。

界面支持键盘导航、系统缩放、减少透明度和减少动画。视觉效果不能降低路径、错误、Key 状态或当前目标的可读性。

## 11. 设计约束和已知风险

### 11.1 Antigravity 版本差异

官方文档当前同时定义管理员文件、环境变量和用户 settings 的优先级。实际 CLI 版本可能改变用户文件 schema 或平台支持。适配器必须先检测版本和文件能力；没有可靠能力时显示不支持，不静默写入。

### 11.2 Windows 原生 agy

官方企业网关文档目前没有把 Windows 原生 agy CLI 列入 CLI 支持平台。Windows GUI 仍可探测和管理已安装 CLI 的官方用户配置，原生目标当前禁用网关模式并提示使用 WSL2；待官方支持后再开放。

### 11.3 系统凭据

Linux Secret Service、Windows Credential Manager、macOS Keychain 和 WSL 跨边界读取的行为需要平台测试。没有可靠凭据存储时必须 fail closed。

### 11.4 GPUI 液态玻璃

GPUI/GPUI KIT 的窗口级 blur、渲染器和操作系统材质存在差异。产品验收的是一致的信息层级和视觉语言，不是三平台相同的 backdrop blur。GPUI KIT 依赖版本必须锁定，目标平台真实构建后再冻结视觉能力矩阵。

### 11.5 原生文件契约

实际 CLI 版本、认证文件 schema、配置字段和默认路径必须在适配器实现前用安装版本和官方文档核验。Akmux 不实现猜测性的迁移，不覆盖无法解析的文件。

## 12. 验收标准

### 12.1 目标和配置

- GUI 可以发现原生主机和 WSL2 目标；
- WSL 发行版、用户、HOME 和配置文件路径不会互相混用；
- 每个目标可以为三个工具分别创建多个配置并切换一个当前配置；
- 配置草稿、应用状态和外部变更清晰可见；
- 旧 Akmux/ccswitch 数据库不会被读取或自动迁移。

### 12.2 Antigravity

- 网关模式写入用户 settings 的受管 gateway 字段；
- 官方模式清除受管 gateway 字段；
- 其他 Antigravity settings 保留；
- GUI 不加载模型列表，agy /model 负责显示；
- Windows 不支持网关时明确显示不支持；
- 管理员文件或环境覆盖时显示实际来源。

### 12.3 Codex

- 官方和第三方都保持 model_provider = "akmux"；
- 官方模式清理第三方 URL、Key 和 Catalog 引用；
- 第三方模式只切换 URL，把 Key 写入 auth.json；
- Catalog 可以在 GUI 中编辑、校验、生成和恢复；
- WSL 的 config.toml 引用 WSL 可访问的物化 Catalog；
- 非受管 TOML 字段保留。

### 12.4 Claude Code

- 官方模式清理全部 Akmux 管理字段；
- 第三方模式写入 URL/Key；
- 六个模型覆盖项可以独立为空并单独控制 `[1m]` 后缀；
- 空值删除字段，非空值写入；
- 非受管 env 和顶层 settings 保留。

### 12.5 安全和恢复

- Key 不进入 Akmux 主 JSON、日志、诊断或命令行参数；
- 无凭据存储时不能保存新 Key；
- 原生文件按平台设置最小权限；
- 应用前集中备份到 Akmux backups；
- 失败恢复到上一次成功快照；
- 备份默认不直接展示秘密；
- 用户可以显式恢复并再次验证。

### 12.6 GUI 和平台

- macOS、Linux、Windows 原生构建成功；
- Windows GUI 可以发现并管理 WSL2；
- 中文/English 可切换；
- 视觉 fallback 下信息仍清晰可读；
- 键盘导航、缩放、减少透明度和减少动画有效；
- 无后台服务、云请求、遥测或登录流程。

## 13. 测试策略

### 13.1 Rust 单元测试

覆盖：

- schema 版本、读写和原子替换；
- 目标 ID、WSL 发行版解析和默认用户解析；
- JSON/TOML patch 与未知字段保留；
- 外部变更指纹和冲突分类；
- Antigravity gateway patch；
- Codex provider、auth 和 Catalog 生成；
- Claude 可空模型字段；
- 应用计划、失败恢复和备份索引；
- Key 脱敏和诊断导出；
- 凭据存储抽象的 fake 实现。

### 13.2 集成测试

使用没有真实 Key 的临时目标目录和 fake CLI：

- 原生主机三工具配置应用；
- WSL 命令调用和路径物化；
- 官方模式清理；
- 第三方 URL/Key/Catalog；
- 原生文件外部修改；
- 损坏文件拒绝覆盖；
- 应用中断和恢复；
- 多目标之间没有路径、Key 或 Catalog 串用。

### 13.3 GUI 测试

覆盖：

- 目标发现和失效状态；
- 工具卡片和配置编辑；
- Codex Catalog 编辑器；
- 差异预览、应用、失败、恢复；
- 备份浏览和恢复；
- 中文/English；
- 键盘导航和减少透明度；
- GPUI KIT 在每个首发平台的构建和基本渲染。

### 13.4 发布前手工矩阵

至少验证：

- macOS 原生三个 CLI；
- Linux Ubuntu 24.04 原生三个 CLI；
- Windows 原生 Claude/Codex 和可探测的 agy；
- Windows WSL2 Ubuntu、Debian 或等价发行版；
- Windows Credential Manager、macOS Keychain、Linux Secret Service；
- WSL 配置文件、auth.json 和 Catalog 的读写权限；
- GPUI blur 可用和 fallback 两种视觉状态；
- 无凭据、无 CLI、低版本 CLI、损坏配置和外部覆盖。

## 14. 实施顺序

### Phase 0：适配器和平台可行性验证

- 锁定 GPUI/GPUI KIT 版本并完成四类平台构建；
- 用安装版本核验三种 CLI 的路径、字段和认证文件；
- 验证 Antigravity 用户 settings、管理员覆盖和 Windows 能力探测；
- 验证 WSL 默认用户、HOME、权限和 Catalog 物化；
- 验证三平台凭据存储和安全备份。

Phase 0 未通过前不冻结 UI 细节和文件契约。

### Phase 1：Rust 核心

- schema、目标模型、配置存储；
- 凭据存储抽象；
- 备份、恢复、脱敏；
- patch/merge、外部变更和应用事务；
- fake CLI 和临时文件测试。

### Phase 2：三种工具适配器

- Antigravity；
- Codex provider/auth/Catalog；
- Claude Code；
- 原生状态读取和验证；
- WSL 目标执行器。

### Phase 3：GPUI GUI

- 目标导航；
- 工具卡片；
- 配置编辑器；
- Codex Catalog 编辑器；
- 差异、应用、备份和恢复；
- 语言、可访问性和液态玻璃 fallback。

### Phase 4：平台验证和发布

- macOS/Linux/Windows 构建；
- WSL2 真实环境；
- 凭据和备份安全验证；
- CLI 版本兼容矩阵；
- 文档、安装包和验收测试。
