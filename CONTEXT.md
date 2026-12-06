# AkironMux

AkironMux manages model-provider configuration for Antigravity CLI, Codex CLI and
Claude Code. This glossary defines the language used across the product.

## Targets

**Execution Target**（执行目标）:
An environment with its own user directory, CLI installation state and native
configuration files. It is a native host (macOS, Linux, Windows) or one WSL2
distribution on Windows.
_Avoid_: machine, backend, session host

**Native Target**:
The local operating-system user environment. Its ID is stable on one machine.
_Avoid_: local backend

**WSL Target**:
One installed WSL2 distribution and its default user. Two distributions on the
same Windows host are two targets.
_Avoid_: WSL environment, distribution profile

**Target Path**:
The pair of a native path (as seen inside the target) and a host path (as seen by
the GUI process). WSL targets use `/home/...` natively and a `\\wsl.localhost\`
UNC path for GUI-side file I/O.
_Avoid_: config path

## Configuration

**Tool**（工具）:
One of the supported CLIs: Antigravity, Codex or Claude Code.
_Avoid_: app, agent

**Profile**（配置）:
A named provider plan for one tool on one target. It is either official mode or
third-party mode. Multiple profiles may exist; exactly one may be active.
_Avoid_: provider row, account

**Official Mode**（官方模式）:
Clears Akmux-managed third-party overrides and lets the native CLI use official
login and default service. Akmux never performs OAuth or starts login flows.
_Avoid_: default mode, login profile

**Third-Party Mode**（第三方模式）:
Writes a third-party URL, key reference and tool-specific overrides.
_Avoid_: proxy mode, custom mode

**Desired State**（期望状态）:
The active profile and tool fields stored in Akmux's `config.json`.
_Avoid_: source of truth

**Applied State**（应用状态）:
What the native files actually contain after a successful apply, including file
fingerprints and the non-secret values Akmux wrote.
_Avoid_: native state, runtime state

**Managed Field**（受管字段）:
A field Akmux explicitly owns for a tool and may write or clean. Other fields are
unmanaged and must be preserved.
_Avoid_: our field

**External Change**（外部变更）:
A change to a native file made outside Akmux. Managed-field changes require an
explicit override; unmanaged changes are merged; corrupt files are never
overwritten.
_Avoid_: drift, conflict (use the specific kind)

**Generated File**（生成文件）:
A file Akmux materializes for a tool, such as the Codex Catalog referenced by
`model_catalog_json`.
_Avoid_: cache, temporary file

## Security and Recovery

**Credential Reference**（凭据引用）:
The `credential://...` identifier stored in `config.json`. It is not the secret;
the secret lives in the operating-system credential store.
_Avoid_: key, token

**Central Backup**（集中式备份）:
A snapshot stored under `<akmux-config>/backups/`, never beside the native file.
Snapshots containing secrets are encrypted with a key held in the credential
store.
_Avoid_: .bak, local backup

**Apply Transaction**（应用事务）:
The per-target × per-tool sequence of backup, atomic write, verification and
record update. A failure restores the files present before the transaction.
_Avoid_: sync, deploy

**Verification**（验证）:
Re-reading native files after an apply and comparing managed fields, secret
presence and file fingerprints with the expected state.
_Avoid_: check, validation
