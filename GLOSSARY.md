# AkironMux

AkironMux is a cross-platform multi-agent desktop and mobile workbench that manages conversations, workspaces, history, skills, MCP servers, and provider configurations across multiple coding CLI agents on local, WSL, and remote hosts.

## Language

**Host**:
A machine or environment (local OS, WSL distribution, or remote machine) that runs **Agent** sessions, owns local workspaces, and exposes them to desktop and mobile clients.
_Avoid_: Server, node, backend

**Agent**:
An AI coding CLI tool integrated into a **Host** (such as Codex, Antigravity, or Pi) that executes turns within a **Thread**.
_Avoid_: Tool, engine, bot, provider

**Agent ID**:
The stable, canonical lowercase identifier of an **Agent** (for example, `codex`, `antigravity`, `pi`), open to new values without requiring protocol or client enum changes.
_Avoid_: Agent kind, tool ID

**Agent Descriptor**:
The metadata and capability declaration published by a **Host** for an **Agent** — including display name, icon key, **Model Scope**, default context window, and which optional capabilities the **Agent** supports.
_Avoid_: Agent manifest, agent info, agent schema

**Agent Adapter**:
The unified integration unit for one **Agent** on a **Host**, implementing core runtime execution and optionally supplying history, external lock detection, model/command catalog, skill config, MCP config, and provider config capabilities.
_Avoid_: Driver (when referring to the full agent integration), plugin, handler

**Agent Registry**:
The **Host**-side catalog of all available **Agent Adapters**, responsible for capability lookup and lifecycle coordination without hardcoding specific **Agents**.
_Avoid_: Driver map, tool registry

**Enabled Agents**:
The user-selected subset of registered **Agents** active on a **Host**; disabled **Agents** are excluded from history scanning, session creation, skill management, and model selection.
_Avoid_: Installed agents, connected tools

**Thread**:
A conversation bound to one **Host**, one **Agent**, and one working directory (either in Session Space or Project Space), containing ordered **Turns** and optional unconsumed queued inputs.
_Avoid_: Chat, session (when referring to the AkironMux conversation record rather than the live CLI process)

**Thread Viewport**:
A live interactive view of one **Thread** — either the primary workspace view or the right-sidebar side-chat view — that folds live timeline events, paces streaming output, preserves context-usage continuity, and auto-follows new output while pinned to the bottom.
_Avoid_: Chat pane, timeline copy

**Runtime Session**:
The live running **Agent** CLI process attached to a **Thread** while executing or awaiting interaction.
_Avoid_: Thread, worker, connection

**Turn**:
One user-initiated or scheduled execution cycle inside a **Thread**, progressing through queued, running, waiting for interaction, and terminal states.
_Avoid_: Message, request, round

**Model Scope**:
Whether selecting a model applies independently to a single **Thread** (per-thread scope) or globally across all **Threads** of that **Agent** on the **Host** (global scope).
_Avoid_: Model mode, global toggle

**External Session Lock**:
A state in which a **Thread**'s underlying native CLI conversation is currently open in another application on the same **Host**, preventing AkironMux from racing with it until closed or forked.
_Avoid_: Conflict state, busy lock
