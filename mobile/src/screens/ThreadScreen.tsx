import React, { useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { CanonicalTimelineItem, Thread } from "../sdk/generated/protocol";
import { MobileNeutralPalette } from "../theme";

interface ThreadScreenProps {
  palette: MobileNeutralPalette;
  thread: Thread;
  onSendTurn: (text: string) => void;
  onResolveApproval: (approvalId: string, optionId: string) => void;
  onOpenDiff: () => void;
  onOpenBrowser: () => void;
}

export function ThreadScreen({
  palette,
  thread,
  onSendTurn,
  onResolveApproval,
  onOpenDiff,
  onOpenBrowser,
}: ThreadScreenProps) {
  const [draft, setDraft] = useState("");
  const [expandedCards, setExpandedCards] = useState<Record<string, boolean>>({});

  const toggleCard = (id: string) => setExpandedCards((prev) => ({ ...prev, [id]: !prev[id] }));

  // Find latest unresolved approval for the persistent bottom approval bar (`PLAN.md` Step 3.5.3)
  let pendingApproval: Extract<CanonicalTimelineItem, { kind: "approval_request" }> | null = null;
  for (const turn of thread.turns) {
    for (const item of turn.items) {
      if (item.kind === "approval_request" && !item.resolution) {
        pendingApproval = item;
      }
    }
  }

  return (
    <View style={[styles.container, { backgroundColor: palette.canvasBg }]}>
      <View style={[styles.header, { borderBottomColor: palette.border }]}>
        <View style={{ flex: 1 }}>
          <Text style={[styles.title, { color: palette.textPrimary }]} numberOfLines={1}>
            {thread.summary.title}
          </Text>
          <Text style={[styles.meta, { color: palette.textSecondary }]}>
            {thread.summary.agent} · +{thread.summary.additions} -{thread.summary.deletions}
          </Text>
        </View>
        <View style={styles.headerActions}>
          <Pressable style={[styles.pill, { borderColor: palette.border }]} onPress={onOpenDiff}>
            <Text style={{ color: palette.textPrimary, fontSize: 12 }}>Diff</Text>
          </Pressable>
          <Pressable style={[styles.pill, { borderColor: palette.border }]} onPress={onOpenBrowser}>
            <Text style={{ color: palette.textPrimary, fontSize: 12 }}>Browser</Text>
          </Pressable>
        </View>
      </View>

      <ScrollView style={styles.timeline} contentContainerStyle={styles.timelineContent}>
        {thread.turns.flatMap((turn) =>
          turn.items.map((item) => {
            if (item.kind === "user_message") {
              return (
                <View key={item.id} style={[styles.userBubble, { backgroundColor: palette.cardBg }]}>
                  <Text style={{ color: palette.textPrimary, fontSize: 14 }}>{item.text}</Text>
                </View>
              );
            }
            if (item.kind === "assistant_markdown") {
              return (
                <View key={item.id} style={styles.assistantBlock}>
                  <Text style={{ color: palette.textPrimary, fontSize: 14, lineHeight: 21 }}>{item.markdown}</Text>
                </View>
              );
            }
            if (item.kind === "reasoning" || item.kind === "tool_call") {
              const open = Boolean(expandedCards[item.id]);
              const header =
                item.kind === "reasoning" ? `Reasoning · ${item.summary}` : `Tool · ${item.title} (${item.status})`;
              const body = item.kind === "reasoning" ? item.content_markdown : item.output;
              return (
                <Pressable
                  key={item.id}
                  style={[styles.card, { backgroundColor: palette.surfaceBg, borderColor: palette.border }]}
                  onPress={() => toggleCard(item.id)}
                >
                  <Text style={{ color: palette.textSecondary, fontSize: 12, fontWeight: "600" }}>
                    {open ? "▾ " : "▸ "}
                    {header}
                  </Text>
                  {open && <Text style={{ color: palette.textPrimary, fontSize: 12, marginTop: 6 }}>{body}</Text>}
                </Pressable>
              );
            }
            if (item.kind === "approval_request") {
              return (
                <View key={item.id} style={[styles.card, { backgroundColor: palette.surfaceBg, borderColor: palette.statusWarn }]}>
                  <Text style={{ color: palette.textPrimary, fontSize: 13, fontWeight: "600" }}>Approval · {item.title}</Text>
                  <Text style={{ color: palette.textSecondary, fontSize: 12, marginVertical: 4 }}>{item.command_or_diff}</Text>
                  {item.resolution ? (
                    <Text style={{ color: palette.statusOk, fontSize: 12 }}>Resolved: {item.resolution.option_id}</Text>
                  ) : (
                    <Text style={{ color: palette.statusWarn, fontSize: 12 }}>Action required below</Text>
                  )}
                </View>
              );
            }
            if (item.kind === "context_compaction") {
              const label =
                item.status === "running" || item.status === "pending"
                  ? "Compacting context…"
                  : item.status === "cancelled"
                    ? "Context compaction cancelled"
                    : item.status === "failed"
                      ? `Context compaction failed${item.error ? `: ${item.error}` : ""}`
                      : "Context compacted";
              const color =
                item.status === "failed"
                  ? palette.statusError
                  : item.status === "cancelled"
                    ? palette.statusWarn
                    : palette.textSecondary;
              return (
                <View key={item.id} style={[styles.card, { backgroundColor: palette.surfaceBg, borderColor: palette.border }]}>
                  <Text style={{ color, fontSize: 12, fontWeight: "500", textAlign: "center" }}>{label}</Text>
                </View>
              );
            }
            if (item.kind === "user_question_request") {
              const summary = item.resolution
                ? item.resolution.cancelled
                  ? "Question skipped"
                  : item.resolution.answers.map((a) => a.answers.join(", ")).join(" · ") || "Answered"
                : item.questions.map((q) => q.question).join(" / ");
              return (
                <View key={item.id} style={[styles.card, { backgroundColor: palette.surfaceBg, borderColor: item.resolution ? palette.border : palette.statusWarn }]}>
                  <Text style={{ color: palette.textPrimary, fontSize: 13, fontWeight: "600" }}>
                    {item.title || "Question"}
                  </Text>
                  <Text style={{ color: item.resolution ? palette.statusOk : palette.textSecondary, fontSize: 12, marginTop: 4 }}>
                    {summary}
                  </Text>
                </View>
              );
            }
            return null;
          }),
        )}
      </ScrollView>

      {pendingApproval && (
        <View style={[styles.approvalBar, { backgroundColor: palette.surfaceBg, borderTopColor: palette.border }]}>
          <Text style={[styles.approvalTitle, { color: palette.textPrimary }]} numberOfLines={1}>
            ⚠ {pendingApproval.title}
          </Text>
          <View style={styles.approvalBtns}>
            {pendingApproval.options.map((opt) => (
              <Pressable
                key={opt.option_id}
                style={[
                  styles.approvalBtn,
                  {
                    backgroundColor: opt.kind.startsWith("allow") ? palette.primaryBtnBg : palette.cardBg,
                    borderColor: palette.border,
                  },
                ]}
                onPress={() => onResolveApproval(pendingApproval!.approval_id, opt.option_id)}
              >
                <Text style={{ color: opt.kind.startsWith("allow") ? palette.primaryBtnFg : palette.textPrimary, fontSize: 13, fontWeight: "600" }}>
                  {opt.label}
                </Text>
              </Pressable>
            ))}
          </View>
        </View>
      )}

      <View style={[styles.composer, { borderTopColor: palette.border, backgroundColor: palette.canvasBg }]}>
        <TextInput
          value={draft}
          onChangeText={setDraft}
          placeholder="Message or dictate with keyboard mic…"
          placeholderTextColor={palette.textSecondary}
          style={[styles.input, { color: palette.textPrimary, backgroundColor: palette.cardBg }]}
          multiline
        />
        <Pressable
          style={[styles.sendBtn, { backgroundColor: palette.primaryBtnBg }]}
          onPress={() => {
            if (!draft.trim()) return;
            onSendTurn(draft.trim());
            setDraft("");
          }}
        >
          <Text style={{ color: palette.primaryBtnFg, fontWeight: "600" }}>Send</Text>
        </Pressable>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1 },
  header: { flexDirection: "row", alignItems: "center", padding: 12, borderBottomWidth: 1, gap: 8 },
  title: { fontSize: 15, fontWeight: "600" },
  meta: { fontSize: 11 },
  headerActions: { flexDirection: "row", gap: 6 },
  pill: { paddingHorizontal: 10, paddingVertical: 5, borderRadius: 8, borderWidth: 1 },
  timeline: { flex: 1 },
  timelineContent: { padding: 14, gap: 10 },
  userBubble: { alignSelf: "flex-end", maxWidth: "85%", padding: 12, borderRadius: 16 },
  assistantBlock: { paddingVertical: 4 },
  card: { padding: 10, borderRadius: 10, borderWidth: 1 },
  approvalBar: { padding: 12, borderTopWidth: 1, gap: 8 },
  approvalTitle: { fontSize: 13, fontWeight: "600" },
  approvalBtns: { flexDirection: "row", gap: 8 },
  approvalBtn: { flex: 1, paddingVertical: 10, borderRadius: 8, borderWidth: 1, alignItems: "center" },
  composer: { flexDirection: "row", alignItems: "flex-end", padding: 10, borderTopWidth: 1, gap: 8 },
  input: { flex: 1, borderRadius: 16, paddingHorizontal: 12, paddingVertical: 8, maxHeight: 100, fontSize: 14 },
  sendBtn: { paddingHorizontal: 14, paddingVertical: 10, borderRadius: 16 },
});
