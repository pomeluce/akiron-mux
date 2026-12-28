# AkironMux

AkironMux is a cross-host multi-agent desktop and mobile workspace for **Codex**,
**Antigravity**, and **Pi**. This glossary defines the canonical language used across
the product, protocol, daemon, desktop client, and mobile client.

## Hosts and Connections

**Host**（主机）:
An operating-system user environment running a **Host Daemon** that owns
**Threads**, **Projects**, **Worktrees**, **Browser Sessions**, **Workflow
Runs**, **Scheduled Tasks**, and **Provider Profiles**. A **Host** is a
**Local Host**, a **WSL Host**, or a **Remote Host**.
_Avoid_: target, machine, backend, server

**Host Daemon**（主机守护进程）:
The headless `akmuxd` service running inside a **Host** that manages live
**Agent** processes, **Native History** indexing, Git **Worktrees**,
**Browser Sessions**, **Workflow Runs**, **Scheduled Tasks**, and
**Provider Profiles**.
_Avoid_: backend service, proxy

**Local Host**（本机主机）:
The operating-system user environment on which the **Desktop Client** runs.
_Avoid_: native target, local backend

**WSL Host**（WSL 主机）:
An installed WSL2 distribution on Windows running its own Linux **Host Daemon**
inside the distribution. Two distributions on the same Windows machine are two
independent **Hosts**.
_Avoid_: WSL target, WSL environment, distribution profile

**Remote Host**（远程主机）:
A **Host** on another machine reached over **SSH Tunnel**, **Direct E2EE
Connection**, or **E2EE Relay**.
_Avoid_: remote backend, cloud box

**Desktop Client**（桌面端）:
The GPUI desktop application (`akmux`) that connects to one or more **Hosts**.
_Avoid_: GUI, app

**Mobile Client**（移动端）:
The Expo (React Native) iOS and Android companion application that connects to
**Hosts** for monitoring, conversation, **Approval Requests**, diff review, and
live **Browser Session** viewing.
_Avoid_: mobile web, PWA

**SSH Tunnel**（SSH 隧道连接）:
A **Desktop Client**-to-**Remote Host** transport that reuses the user's SSH
configuration and keys to reach or bootstrap `akmuxd` without opening public
ports.
_Avoid_: SSH backend

**Direct E2EE Connection**（端到端加密直连）:
A direct client-to-**Host** network connection over LAN, Tailscale/WireGuard, or
direct address protected at the application layer with mutual cryptographic
authentication and end-to-end encryption.
_Avoid_: plain LAN connection, unencrypted direct mode

**E2EE Relay**（端到端加密中继）:
An optional, self-hostable zero-knowledge byte forwarder used for NAT traversal
when a **Direct E2EE Connection** is unavailable. It cannot decrypt client–**Host**
payloads.
_Avoid_: cloud server, proxy backend

**Pairing Offer**（配对凭据）:
A short-lived out-of-band link or QR code emitted by a **Host** containing its
static public key, endpoint hints, and single-use pairing token used to register
a **Device Identity**.
_Avoid_: API key, invite code

**Device Identity**（设备身份）:
A client's persistent cryptographic keypair registered on a **Host** after
pairing and independently revocable per device.
_Avoid_: login token, session cookie

**Push Bridge**（密文推送桥接）:
An optional, stateless relay endpoint that forwards opaque client-encrypted
notification payloads from a **Host Daemon** to APNs or FCM without ever seeing
plaintext content.
_Avoid_: push server, notification cloud

## Agents and Conversations

**Agent**:
An executable AI coding CLI orchestrated by a **Host Daemon**. Supported
**Agents** are **Codex** (`codex`), **Antigravity** (`agy`), and **Pi** (`pi`).
Claude Code remains explicitly excluded.
_Avoid_: tool, provider, model

**Enabled Agent**（已启用 Agent）:
A supported **Agent** explicitly enabled by the user in Settings on a **Host**
(`enabled_agents`). Only **Enabled Agents** participate in **Native History**
scanning, sidebar **Thread** lists, quick search, **Composer** selection,
**Slash Commands**, **Skill Manager**, **Workflows**, **Scheduled Tasks**, and
**Workspace Inspection MCP**. Disabling an **Agent** hides it cleanly without
deleting native CLI files or user metadata.
_Avoid_: installed agent, active tool

**New Thread Draft**（新建对话草稿态）:
The unpersisted empty conversation view shown when clicking "New thread", where
the user freely picks **Host**, **Session Space**/**Project**, **Worktree**,
**Agent**, model, and thinking level in the floating composer before sending the
first message. A persistent **Thread** is created only upon first submission.
_Avoid_: blank thread, dummy session

**Activity Summary**（活动过程折叠摘要）:
A single collapsible Timeline disclosure grouping consecutive reasoning blocks,
tool calls, and subagent runs within a **Turn** (collapsed by default in Codex /
ChatGPT style, expandable on demand).
_Avoid_: raw tool log, trace dump

**Slash Command**（斜杠指令）:
A `/` command triggered inside the floating composer that invokes **Agent**
built-in actions, enabled **Skills**, plugins/extensions, prompt templates, or
workspace shortcuts.
_Avoid_: macro, chat trigger

**Context Mention**（上下文引用）:
An `@` reference inserted as a structured chip inside the composer pointing to a
workspace file, Git diff, **Browser Session** page/errors, or **Skill**.
_Avoid_: tag, link

**Skill**（技能）:
An Agent Skills specification directory containing `SKILL.md` (with optional
scripts, references, and assets) discovered from shared (`~/.agents/skills`,
`.agents/skills`) or **Agent**-specific directories and managed per **Host** ×
per **Agent** in Settings.
_Avoid_: prompt snippet, plugin

**Skill Manager**（Skill 管理中心）:
The dedicated Settings section that discovers, validates, creates, imports,
edits, deletes, and toggles **Skills** independently for each enabled **Agent**
on a **Host** without breaking native symlinks.
_Avoid_: plugin store

**Workspace File Explorer**（工作区文件查看器）:
The read-only file tree and syntax-highlighted preview tab inside the right
collapsible Inspector (modeled after ChatGPT / Codex Desktop) supporting search,
Git status badges, image preview, and one-click `@` citation into the composer.
_Avoid_: IDE sidebar, file manager

**Thread**（会话线程）:
A persistent conversation unit owned by a **Host**, bound to one **Agent** and
one working directory or **Worktree**, rendered as a structured **Timeline**.
_Avoid_: chat, terminal, managed session

**Timeline**（时间线）:
The normalized sequence of **Turns** and structured items (user messages,
reasoning blocks, assistant Markdown, tool calls, file diffs, **Approval
Requests**, subagent activity, and browser snapshots) rendered identically across
clients.
_Avoid_: transcript, log, terminal buffer

**Turn**（轮次）:
One user submission and the primary **Agent** execution cycle that responds to
it, including any internal child subagent runs.
_Avoid_: message, request

**Turn Queue**（轮次队列）:
The per-**Thread** serialized execution queue owned by a **Host Daemon** that
guarantees at most one active **Turn** runs on a **Thread** at a time while
ordering manual and scheduled follow-ups safely.
_Avoid_: message queue, job queue

**Approval Request**（审批请求）:
A structured prompt emitted by a running **Agent** or **Workflow Run** asking
the user to approve, deny, or answer before execution continues.
_Avoid_: alert, confirmation popup

**Completion Attention**（完成提醒）:
A client-visible signal that the primary **Agent** **Turn** of a **Thread** has
finished with no active child subagent runs. Child subagent completion alone is
not **Completion Attention**.
_Avoid_: process exit, subagent done

**Interaction Attention**（交互提醒）:
A client-visible signal that a **Thread** or **Workflow Run** is blocked on an
**Approval Request** or user question, whether from the primary **Agent** or a
child subagent.
_Avoid_: completion attention, error notice

**Native History**（原生历史会话）:
A persisted, user-initiated top-level conversation discovered on a **Host** from
Codex, Antigravity, or Pi native files — strictly aligned with each CLI's own
`resume` list (excluding agent-spawned subagent sessions). It renders as a
cleaned read-only **Timeline** and resumes on demand into a live **Thread**.
_Avoid_: archived thread, backup

**Native Session Key**（原生会话键）:
The tuple `(host_id, agent, native_session_id)` that uniquely identifies a
**Native History** record and enforces idempotent resumption without duplicate
**Agent** processes.
_Avoid_: session ID alone

## Workspace Organization and Worktrees

**Session Space**（会话分区）:
The top-level workspace partition for daily conversations, document processing,
discussions, and ad-hoc scripts, backed by the **Host**'s general root and
organized with **Session Groups**.
_Avoid_: general tab, chat mode

**Session Group**（会话分组）:
A user-created collapsible folder in **Session Space** stored in **Host**
metadata so **Threads** can be categorized and moved without mutating native CLI
files.
_Avoid_: tag, project, category

**Project Space**（项目分区）:
The top-level workspace partition containing registered **Projects** for
codebase and repository development.
_Avoid_: repo tab, workspace list

**Project**（项目）:
A user-registered directory on a **Host** that owns **Threads** in its root,
descendants, and associated **Worktrees**.
_Avoid_: folder, workspace

**Discovered Inbox**（已发现会话）:
The navigation bucket for **Native History** discovered on a **Host** outside
registered **Projects** and **Session Space**, allowing inspection, resumption,
promotion to a **Project**, or assignment to a **Session Group**.
_Avoid_: uncategorized, other

**Worktree**（隔离工作树）:
An isolated Git worktree and branch provisioned by a **Host Daemon** for a
**Project** **Thread**, **Workflow Run**, or **Scheduled Task** so concurrent
edits never collide with the main checkout.
_Avoid_: sandbox, clone, temp repo

## Built-in Browser

**Browser Session**（内置浏览器会话）:
A **Host**-managed persistent Chromium instance controlled via CDP and scoped to
a **Project**, **Worktree**, or **Thread**. It streams to clients for human
preview and element annotation, and exposes browser tools to **Agents** for UI
testing and verification.
_Avoid_: webview, embedded tab, dev server

**Browser Profile**（浏览器配置文件）:
The persistent Chromium user-data directory managed by a **Host Daemon** for a
**Project** or scope so manual logins, cookies, and storage survive across
**Agent** test runs without polluting the user's personal browser.
_Avoid_: sandbox, cache

## Orchestration and Automations

**Workflow Template**（流程模板）:
A reusable declarative definition specifying a multi-stage sequential **Agent**
pipeline or a parallel multi-**Worktree** fan-out plan, including optional
**Approval Gates**.
_Avoid_: macro, script

**Workflow Run**（流程运行实例）:
One live or completed execution of a **Workflow Template** managed by a
**Host Daemon**, tracking stage states, handoff artifacts, and aggregated diffs.
_Avoid_: job, batch

**Approval Gate**（人工审批门控）:
An explicit pause point between stages of a **Workflow Run** where the user
reviews intermediate artifacts or diffs before the next stage begins.
_Avoid_: breakpoint, prompt

**Scheduled Task**（定时任务）:
A persisted one-shot or recurring automation owned by a **Host Daemon** with an
explicit prompt or goal, schedule, repeat rule, and permission policy. It runs
either in **Fresh Run Mode** (starting a new **Thread** or **Workflow Run**) or
in **Thread-Bound Mode** (appending a new **Turn** into an existing **Thread**
to combine ongoing user notes with scheduled execution).
_Avoid_: cron job, timer

**Thread-Bound Schedule**（会话绑定定时任务）:
A **Scheduled Task** attached to an existing **Thread** so each trigger resumes
that **Thread**'s conversation context, incorporates notes added manually
between runs, and outputs periodic deliverables in place.
_Avoid_: pinned task, chat timer

**Workspace Inspection MCP**（工作区只读检索工具集）:
The built-in read-only MCP server exposed by a **Host Daemon** (when enabled for
a **Thread** or **Scheduled Task**) allowing **Agents** to query **Host**
**Threads**, **Native History** summaries, and **Project** diffs for cross-session
aggregation such as daily or weekly reports.
_Avoid_: history scraper, admin API

**Automations Inbox**（自动化收件箱）:
The dedicated review queue aggregating results, pending **Approval Requests**,
and **Worktree** diffs produced by **Scheduled Tasks** and background
**Workflow Runs**.
_Avoid_: logs, notification center

## Provider Configuration

**Provider Profile**（供应商配置）:
A named **Official Mode** or **Third-Party Mode** provider plan for one
**Agent** on one **Host**, managed inside Settings.
_Avoid_: provider row, account

**Official Mode**（官方模式）:
Clears AkironMux-managed third-party overrides so the native CLI uses its
official login and default service. AkironMux never performs OAuth or starts
interactive login flows.
_Avoid_: default mode, login profile

**Third-Party Mode**（第三方模式）:
Writes a third-party URL, **Credential Reference**-backed key, and
**Agent**-specific overrides (such as Codex Custom Catalog or Antigravity wire
protocol).
_Avoid_: proxy mode, custom mode

**Desired State**（期望状态）:
The active **Provider Profile** and fields stored in AkironMux configuration for
a **Host** × **Agent**.
_Avoid_: source of truth

**Applied State**（应用状态）:
What the native CLI configuration files actually contain after a successful
**Apply Transaction**, including file fingerprints and non-secret managed values.
_Avoid_: native state, runtime state

**Managed Field**（受管字段）:
A native configuration field AkironMux explicitly owns and may write or clean.
All other fields are unmanaged and must be preserved.
_Avoid_: our field

**External Change**（外部变更）:
A modification to a native configuration file made outside AkironMux.
Managed-field changes require explicit user resolution; unmanaged changes are
merged; corrupt files are never overwritten.
_Avoid_: drift, conflict

**Generated File**（生成文件）:
An auxiliary file materialized by AkironMux for an **Agent**, such as the Codex
Catalog referenced by `model_catalog_json`.
_Avoid_: cache, temporary file

**Credential Reference**（凭据引用）:
The `credential://...` identifier stored in configuration files. The secret
material itself lives in the **Host**'s OS credential store or **Host Vault**.
_Avoid_: key, token

**Host Vault**（主机加密保险库）:
The file-backed AES-256-GCM secret store used by a **Host Daemon** on headless
Linux or **WSL Hosts** where an interactive OS keyring service is unavailable.
_Avoid_: plaintext store, config secrets

**Central Backup**（集中式备份）:
A configuration snapshot stored under `<akmux-config>/backups/`, never beside
the native CLI file. Snapshots containing secrets are encrypted with a key held
in the credential store.
_Avoid_: .bak, local backup

**Apply Transaction**（应用事务）:
The per-**Host** × per-**Agent** atomic sequence of backup, write, verification,
and record update. Any failure restores the files present before the transaction.
_Avoid_: sync, deploy
