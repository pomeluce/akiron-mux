/**
 * Pure, headless-testable Mobile Workspace State Controller (`PLAN.md` Step 3.5).
 *
 * Powers:
 * - Multi-Host switcher with strict per-Host state isolation
 * - Unified Inbox aggregating pending Approval Requests, Automations & active threads
 * - Dual-Partition projection (Session Space + manual Groups, Project Space + Worktrees, Discovered Inbox)
 * - Streaming Timeline delta merging with `event_seq` deduplication
 * - Idempotent Approval convergence across Mobile & Desktop
 * - Lightweight Diff parser & Browser viewport gesture coordinate mapping
 */

import {
  AgentDescriptor,
  AgentKind,
  ApprovalResolution,
  AutomationInboxItem,
  BrowserSessionInfo,
  CanonicalTimelineItem,
  HostInfo,
  Project,
  RpcEventEnvelope,
  SessionGroup,
  Thread,
  ThreadSummary,
  TurnStatus,
} from "./generated/protocol";

export interface UnifiedInboxEntry {
  id: string;
  hostId: string;
  hostName: string;
  priority: "approval" | "automation" | "active";
  title: string;
  subtitle: string;
  threadId?: string | null;
  approvalId?: string | null;
  updatedAt: string;
}

export interface ParsedDiffFile {
  path: string;
  additions: number;
  deletions: number;
  lines: Array<{ kind: "add" | "del" | "hunk" | "ctx"; text: string }>;
}

export interface HostSnapshotState {
  info: HostInfo;
  groups: SessionGroup[];
  projects: Project[];
  threads: ThreadSummary[];
  threadDetails: Record<string, Thread>;
  automationInbox: AutomationInboxItem[];
  browserSession: BrowserSessionInfo | null;
  lastEventSeq: number;
}

export class MobileWorkspaceStore {
  private readonly hosts = new Map<string, HostSnapshotState>();
  private activeHostId: string | null = null;
  private readonly resolvedApprovals = new Set<string>();

  upsertHost(snapshot: HostSnapshotState): void {
    this.hosts.set(snapshot.info.host_id, snapshot);
    if (!this.activeHostId) {
      this.activeHostId = snapshot.info.host_id;
    }
  }

  listHosts(): HostInfo[] {
    return Array.from(this.hosts.values()).map((h) => h.info);
  }

  getActiveHost(): HostSnapshotState | null {
    return this.activeHostId ? (this.hosts.get(this.activeHostId) ?? null) : null;
  }

  switchHost(hostId: string): HostSnapshotState {
    const found = this.hosts.get(hostId);
    if (!found) {
      throw new Error(`Unknown host ${hostId}`);
    }
    this.activeHostId = hostId;
    return found;
  }

  /**
   * Builds the cross-Host **Unified Inbox** (`PLAN.md` Step 3.5.1):
   * 1) Pending Approval Requests (`attention === "interaction"`) pinned at top
   * 2) Automations Inbox outputs
   * 3) Active / running threads
   */
  buildUnifiedInbox(): UnifiedInboxEntry[] {
    const approvals: UnifiedInboxEntry[] = [];
    const automations: UnifiedInboxEntry[] = [];
    const active: UnifiedInboxEntry[] = [];

    for (const host of this.hosts.values()) {
      const enabled = host.info.enabled_agents;
      for (const thr of host.threads) {
        if (enabled && !enabled.includes(thr.agent)) continue;
        if (thr.attention === "interaction") {
          approvals.push({
            id: `apr:${host.info.host_id}:${thr.id}`,
            hostId: host.info.host_id,
            hostName: host.info.display_name,
            priority: "approval",
            title: thr.title,
            subtitle: `${thr.agent} · Waiting for approval`,
            threadId: thr.id,
            updatedAt: thr.updated_at,
          });
        } else if (thr.active_turn_status === "running" || thr.active_turn_status === "queued") {
          active.push({
            id: `act:${host.info.host_id}:${thr.id}`,
            hostId: host.info.host_id,
            hostName: host.info.display_name,
            priority: "active",
            title: thr.title,
            subtitle: `${thr.agent} · Running`,
            threadId: thr.id,
            updatedAt: thr.updated_at,
          });
        }
      }
      for (const auto of host.automationInbox) {
        automations.push({
          id: `auto:${host.info.host_id}:${auto.id}`,
          hostId: host.info.host_id,
          hostName: host.info.display_name,
          priority: "automation",
          title: auto.title,
          subtitle: `${auto.status} · ${auto.summary}`,
          threadId: auto.thread_id ?? null,
          updatedAt: auto.updated_at,
        });
      }
    }

    const byTimeDesc = (a: UnifiedInboxEntry, b: UnifiedInboxEntry) => b.updatedAt.localeCompare(a.updatedAt);
    return [...approvals.sort(byTimeDesc), ...automations.sort(byTimeDesc), ...active.sort(byTimeDesc)];
  }

  /** Dual-Partition Sidebar projection for the active Host (`PLAN.md` Step 3.5.2). */
  getDualPartitionProjection() {
    const host = this.getActiveHost();
    if (!host) {
      return {
        pinnedSessions: [] as ThreadSummary[],
        groupedSessions: [] as Array<{ group: SessionGroup; threads: ThreadSummary[] }>,
        ungroupedSessions: [] as ThreadSummary[],
        projectBuckets: [] as Array<{ project: Project; threads: ThreadSummary[] }>,
        discoveredThreads: [] as ThreadSummary[],
      };
    }

    const pinnedSessions: ThreadSummary[] = [];
    const byGroup = new Map<string, ThreadSummary[]>();
    const ungroupedSessions: ThreadSummary[] = [];
    const byProject = new Map<string, ThreadSummary[]>();
    const discoveredThreads: ThreadSummary[] = [];

    const enabled = host.info.enabled_agents;
    for (const t of host.threads) {
      if (enabled && !enabled.includes(t.agent)) continue;
      if (t.space === "session") {
        if (t.pinned) pinnedSessions.push(t);
        else if (t.group_id) {
          const list = byGroup.get(t.group_id) ?? [];
          list.push(t);
          byGroup.set(t.group_id, list);
        } else {
          ungroupedSessions.push(t);
        }
      } else if (t.space === "project") {
        if (t.project_id) {
          const list = byProject.get(t.project_id) ?? [];
          list.push(t);
          byProject.set(t.project_id, list);
        }
      } else {
        discoveredThreads.push(t);
      }
    }

    const sortedGroups = [...host.groups].sort((a, b) => a.sort_order - b.sort_order);
    return {
      pinnedSessions,
      groupedSessions: sortedGroups.map((group) => ({ group, threads: byGroup.get(group.id) ?? [] })),
      ungroupedSessions,
      projectBuckets: host.projects.map((project) => ({ project, threads: byProject.get(project.id) ?? [] })),
      discoveredThreads,
    };
  }

  moveThreadToGroup(hostId: string, threadId: string, groupId: string | null): void {
    const host = this.hosts.get(hostId);
    if (!host) return;
    const summary = host.threads.find((t) => t.id === threadId);
    if (summary) {
      summary.space = "session";
      summary.group_id = groupId;
      summary.project_id = null;
    }
    const detail = host.threadDetails[threadId];
    if (detail) {
      detail.summary.space = "session";
      detail.summary.group_id = groupId;
      detail.summary.project_id = null;
    }
  }

  /**
   * Idempotent approval resolution: prevents double-submitting an approval that was
   * already resolved from either Desktop or Mobile.
   */
  resolveApprovalLocally(hostId: string, threadId: string, approvalId: string, optionId: string): boolean {
    const key = `${hostId}:${approvalId}`;
    if (this.resolvedApprovals.has(key)) {
      return false;
    }
    this.resolvedApprovals.add(key);

    const host = this.hosts.get(hostId);
    if (!host) return true;
    const resolution: ApprovalResolution = {
      option_id: optionId,
      resolved_at: new Date().toISOString(),
      resolved_by: "mobile",
      note: null,
    };
    const detail = host.threadDetails[threadId];
    if (detail) {
      for (const turn of detail.turns) {
        for (const item of turn.items) {
          if (item.kind === "approval_request" && item.approval_id === approvalId) {
            item.resolution = resolution;
          }
        }
      }
      detail.summary.attention = "none";
    }
    const summary = host.threads.find((t) => t.id === threadId);
    if (summary) {
      summary.attention = "none";
    }
    return true;
  }

  /** Applies streaming `RpcEventEnvelope` with strict `event_seq` deduplication. */
  applyEvent(env: RpcEventEnvelope): boolean {
    const host = this.hosts.get(env.host_id);
    if (!host || env.event_seq <= host.lastEventSeq) {
      return false;
    }
    host.lastEventSeq = env.event_seq;

    const ev = env.event;
    switch (ev.kind) {
      case "session_groups_updated":
        host.groups = ev.groups;
        break;
      case "projects_updated":
        host.projects = ev.projects;
        break;
      case "thread_updated": {
        const { kind: _k, ...summary } = ev;
        const idx = host.threads.findIndex((t) => t.id === summary.id);
        if (idx >= 0) host.threads[idx] = summary;
        else host.threads.unshift(summary);
        if (host.threadDetails[summary.id]) {
          host.threadDetails[summary.id].summary = summary;
        }
        break;
      }
      case "thread_deleted":
        host.threads = host.threads.filter((t) => t.id !== ev.thread_id);
        delete host.threadDetails[ev.thread_id];
        break;
      case "turn_started": {
        const detail = host.threadDetails[ev.thread_id];
        if (detail && !detail.turns.some((t) => t.id === ev.turn.id)) {
          detail.turns.push(ev.turn);
        }
        break;
      }
      case "attention_changed": {
        const s = host.threads.find((t) => t.id === ev.thread_id);
        if (s) s.attention = ev.attention;
        if (host.threadDetails[ev.thread_id]) host.threadDetails[ev.thread_id].summary.attention = ev.attention;
        break;
      }
      case "timeline_text_delta": {
        const detail = host.threadDetails[ev.thread_id];
        const turn = detail?.turns.find((t) => t.id === ev.turn_id);
        if (turn) {
          const existing = turn.items.find((i) => i.id === ev.item_id);
          if (existing && existing.kind === "assistant_markdown" && !ev.is_reasoning) {
            existing.markdown += ev.delta;
          } else if (existing && existing.kind === "reasoning" && ev.is_reasoning) {
            existing.content_markdown += ev.delta;
          } else if (ev.is_reasoning) {
            turn.items.push({
              kind: "reasoning",
              id: ev.item_id,
              summary: "Thinking",
              content_markdown: ev.delta,
              collapsed_by_default: true,
            });
          } else {
            turn.items.push({
              kind: "assistant_markdown",
              id: ev.item_id,
              markdown: ev.delta,
            });
          }
        }
        break;
      }
      case "timeline_item_upserted": {
        const detail = host.threadDetails[ev.thread_id];
        const turn = detail?.turns.find((t) => t.id === ev.turn_id);
        if (turn) {
          const idx = turn.items.findIndex((i) => i.id === ev.item.id);
          if (idx >= 0) turn.items[idx] = ev.item;
          else turn.items.push(ev.item);
        }
        break;
      }
      case "turn_finished": {
        const detail = host.threadDetails[ev.thread_id];
        const turn = detail?.turns.find((t) => t.id === ev.turn_id);
        if (turn) {
          turn.status = ev.status;
          turn.error = ev.error ?? null;
        }
        break;
      }
      case "automation_inbox_updated":
        host.automationInbox = ev.items;
        break;
      case "enabled_agents_updated":
        host.info.enabled_agents = ev.agents;
        break;
      case "threads_snapshot_replaced":
        host.threads = ev.threads;
        break;
      default:
        break;
    }
    return true;
  }
}

/** Parses unified git diff patches into per-file collapsible review sections. */
export function parseUnifiedDiff(patch: string): ParsedDiffFile[] {
  const files: ParsedDiffFile[] = [];
  let current: ParsedDiffFile | null = null;

  for (const rawLine of patch.split("\n")) {
    if (rawLine.startsWith("diff --git ")) {
      const match = rawLine.match(/ b\/(.+)$/);
      current = {
        path: match ? match[1] : rawLine.slice(11),
        additions: 0,
        deletions: 0,
        lines: [],
      };
      files.push(current);
      continue;
    }
    if (!current) continue;
    if (rawLine.startsWith("+++") || rawLine.startsWith("---")) continue;
    if (rawLine.startsWith("@@")) {
      current.lines.push({ kind: "hunk", text: rawLine });
    } else if (rawLine.startsWith("+")) {
      current.additions += 1;
      current.lines.push({ kind: "add", text: rawLine });
    } else if (rawLine.startsWith("-")) {
      current.deletions += 1;
      current.lines.push({ kind: "del", text: rawLine });
    } else if (rawLine.length > 0) {
      current.lines.push({ kind: "ctx", text: rawLine });
    }
  }
  return files;
}

/**
 * Maps touch coordinates from a mobile viewport surface onto the Host Chromium
 * logical viewport dimensions (`PLAN.md` Step 3.5.5).
 */
export function mapGestureToBrowserViewport(
  touchX: number,
  touchY: number,
  surfaceWidth: number,
  surfaceHeight: number,
  remoteViewportWidth: number,
  remoteViewportHeight: number,
): { x: number; y: number } {
  if (surfaceWidth <= 0 || surfaceHeight <= 0) {
    return { x: 0, y: 0 };
  }
  const clampedX = Math.max(0, Math.min(surfaceWidth, touchX));
  const clampedY = Math.max(0, Math.min(surfaceHeight, touchY));
  return {
    x: Math.round((clampedX / surfaceWidth) * remoteViewportWidth),
    y: Math.round((clampedY / surfaceHeight) * remoteViewportHeight),
  };
}

/** Resolves any open `AgentId` display name from Host-published `AgentDescriptor`s with graceful fallback (`C5`). */
export function formatAgentDisplayName(agent: AgentKind, registeredAgents?: AgentDescriptor[]): string {
  const match = registeredAgents?.find((d) => d.key === agent || d.id === agent);
  if (match?.display_name) return match.display_name;
  switch (agent) {
    case "codex":
      return "Codex";
    case "antigravity":
      return "Antigravity";
    case "pi":
      return "Pi";
    default:
      return agent
        .split(/[-_]+/)
        .filter(Boolean)
        .map((part) => part[0].toUpperCase() + part.slice(1))
        .join(" ") || agent;
  }
}
