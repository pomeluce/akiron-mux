import React, { useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { AgentDescriptor, AgentKind, Project, SessionGroup, ThreadSummary } from "../sdk/generated/protocol";
import { formatAgentDisplayName } from "../sdk/store";
import { MobileNeutralPalette } from "../theme";

interface WorkspaceScreenProps {
  palette: MobileNeutralPalette;
  hostName: string;
  enabledAgents?: AgentKind[];
  registeredAgents?: AgentDescriptor[];
  pinnedSessions: ThreadSummary[];
  groupedSessions: Array<{ group: SessionGroup; threads: ThreadSummary[] }>;
  ungroupedSessions: ThreadSummary[];
  projectBuckets: Array<{ project: Project; threads: ThreadSummary[] }>;
  discoveredThreads: ThreadSummary[];
  onSelectThread: (threadId: string) => void;
  onCreateThread: (agent: AgentKind) => void;
  onMoveThreadToGroup: (threadId: string, groupId: string | null) => void;
  onTriggerScheduleNow?: (threadId: string) => void;
}

export function WorkspaceScreen({
  palette,
  hostName,
  enabledAgents = ["codex", "antigravity", "pi"],
  registeredAgents,
  pinnedSessions,
  groupedSessions,
  ungroupedSessions,
  projectBuckets,
  discoveredThreads,
  onSelectThread,
  onCreateThread,
  onMoveThreadToGroup,
}: WorkspaceScreenProps) {
  const [showDiscovered, setShowDiscovered] = useState(false);

  const renderThread = (t: ThreadSummary) => (
    <Pressable
      key={t.id}
      style={[styles.threadRow, { backgroundColor: palette.surfaceBg, borderColor: palette.border }]}
      onPress={() => onSelectThread(t.id)}
    >
      <View style={styles.threadLeft}>
        <Text style={[styles.threadTitle, { color: palette.textPrimary }]} numberOfLines={1}>
          {t.worktree_id ? "🌿 " : t.scheduled_task_count > 0 ? "⏰ " : ""}
          {t.title}
        </Text>
        <Text style={[styles.threadMeta, { color: palette.textSecondary }]}>
          {formatAgentDisplayName(t.agent, registeredAgents)}
          {t.next_schedule_run_at ? ` · Next: ${t.next_schedule_run_at}` : ""}
        </Text>
      </View>
      {groupedSessions.length > 0 && t.space === "session" && (
        <Pressable
          style={[styles.movePill, { borderColor: palette.border }]}
          onPress={() => onMoveThreadToGroup(t.id, groupedSessions[0].group.id)}
        >
          <Text style={{ fontSize: 11, color: palette.textSecondary }}>Move</Text>
        </Pressable>
      )}
    </Pressable>
  );

  return (
    <ScrollView style={[styles.container, { backgroundColor: palette.canvasBg }]} contentContainerStyle={styles.content}>
      <View style={styles.topRow}>
        <Text style={[styles.heading, { color: palette.textPrimary }]}>{hostName}</Text>
        <View style={styles.btnRow}>
          {enabledAgents.map((agent, idx) => (
            <Pressable
              key={agent}
              style={[
                styles.newBtn,
                idx === 0 ? { backgroundColor: palette.primaryBtnBg } : { borderColor: palette.border, borderWidth: 1 },
              ]}
              onPress={() => onCreateThread(agent)}
            >
              <Text style={{ color: idx === 0 ? palette.primaryBtnFg : palette.textPrimary, fontSize: 12, fontWeight: "600" }}>
                + {agent === "antigravity" ? "Agy" : formatAgentDisplayName(agent, registeredAgents)}
              </Text>
            </Pressable>
          ))}
        </View>
      </View>

      <Text style={[styles.sectionHeader, { color: palette.textSecondary }]}>SESSION SPACE</Text>
      {pinnedSessions.map(renderThread)}
      {groupedSessions.map(({ group, threads }) => (
        <View key={group.id} style={styles.groupBlock}>
          <Text style={[styles.groupTitle, { color: palette.textSecondary }]}>
            ▾ {group.name} ({threads.length})
          </Text>
          {threads.map(renderThread)}
        </View>
      ))}
      {ungroupedSessions.map(renderThread)}

      <Text style={[styles.sectionHeader, { color: palette.textSecondary, marginTop: 12 }]}>PROJECT SPACE</Text>
      {projectBuckets.map(({ project, threads }) => (
        <View key={project.id} style={styles.groupBlock}>
          <Text style={[styles.groupTitle, { color: palette.textSecondary }]}>
            📁 {project.alias ?? project.name} · {project.current_branch ?? "main"} ({threads.length})
          </Text>
          {threads.map(renderThread)}
        </View>
      ))}

      <Pressable onPress={() => setShowDiscovered((v) => !v)} style={{ marginTop: 12 }}>
        <Text style={[styles.sectionHeader, { color: palette.textSecondary }]}>
          {showDiscovered ? "▾" : "▸"} DISCOVERED INBOX ({discoveredThreads.length})
        </Text>
      </Pressable>
      {showDiscovered && discoveredThreads.map(renderThread)}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1 },
  content: { padding: 16, gap: 8 },
  topRow: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", marginBottom: 4 },
  heading: { fontSize: 18, fontWeight: "600" },
  btnRow: { flexDirection: "row", gap: 8 },
  newBtn: { paddingVertical: 6, paddingHorizontal: 10, borderRadius: 8 },
  sectionHeader: { fontSize: 11, fontWeight: "700", letterSpacing: 0.6 },
  groupBlock: { gap: 6 },
  groupTitle: { fontSize: 12, fontWeight: "500" },
  threadRow: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", padding: 12, borderRadius: 10, borderWidth: 1 },
  threadLeft: { flex: 1, gap: 2 },
  threadTitle: { fontSize: 14, fontWeight: "500" },
  threadMeta: { fontSize: 11 },
  movePill: { paddingHorizontal: 8, paddingVertical: 4, borderRadius: 6, borderWidth: 1, marginLeft: 8 },
});
