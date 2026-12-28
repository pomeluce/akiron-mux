# 0001: Open Agent ID, Agent Descriptor, and Vertical Agent Adapters

AkironMux originally modeled supported coding CLIs with a closed 3-variant enum (`AgentKind`, duplicated as `ToolId` in `akmux-config`) matched across 7 daemon subsystems, the protocol, and both clients. We decided to replace closed agent enums with a validated open `AgentId` newtype, publish per-agent `AgentDescriptor` metadata and capability flags from the Host daemon, and consolidate each agent's integration vertically under a single `AgentAdapter` registered in a compile-time `AgentRegistry` with optional capability sub-traits (`history`, `session_lock`, `catalog`, `skills`, `mcp`, `provider_config`) plus shared protocol/policy bases (`AcpRuntimeBase`, `LivePermissionPolicy`).

## Considered Options

- **Keep closed `AgentKind` enum and add per-subsystem traits**: Still forces protocol, config, desktop, and mobile enum edits for every new agent and leaves each agent scattered across 7 directories.
- **External dynamic plugin runtime (out-of-process/WASM)**: Unnecessary operational complexity because AkironMux only needs clean internal modularity and low-friction onboarding of built-in CLI adapters; open `AgentId` + `AgentDescriptor` still preserves graceful forward compatibility with newer remote Hosts.
- **Replace all provider forms with a generic JSON Schema UI engine**: Would degrade the existing rich Codex TOML catalog, Antigravity Gateway, and Pi `models.json` editors; instead `AgentDescriptor` declares a `provider_ui_kind` (including `None` and `GenericOpenAiEnv` for new agents).

## Consequences

- Adding a new agent requires creating one vertical module under `crates/akmux-daemon/src/agents/<id>/` and registering it once in `AgentRegistry`; minimal ACP agents only implement `descriptor` + `runtime` over `AcpRuntimeBase`.
- Existing SQLite databases and wire JSON remain 100% compatible because canonical lowercase string keys (`"codex"`, `"antigravity"`, `"pi"`) were already stored on disk and over RPC.
- Desktop and Mobile clients render agents, icons (with generic fallback), model scopes, default context windows, and capabilities strictly from `AgentDescriptor`, allowing older clients to talk to newer remote Hosts without crashing on unknown agent IDs.
