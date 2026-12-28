import React from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { UnifiedInboxEntry } from "../sdk/store";
import { MobileNeutralPalette } from "../theme";

interface InboxScreenProps {
  palette: MobileNeutralPalette;
  entries: UnifiedInboxEntry[];
  onOpenEntry: (entry: UnifiedInboxEntry) => void;
}

export function InboxScreen({ palette, entries, onOpenEntry }: InboxScreenProps) {
  return (
    <ScrollView style={[styles.container, { backgroundColor: palette.canvasBg }]} contentContainerStyle={styles.content}>
      <Text style={[styles.heading, { color: palette.textPrimary }]}>Unified Inbox</Text>
      {entries.length === 0 ? (
        <Text style={[styles.empty, { color: palette.textSecondary }]}>
          All clear. Pending approvals, scheduled automation digests, and active runs across all paired Hosts appear here.
        </Text>
      ) : (
        entries.map((entry) => {
          const badgeColor =
            entry.priority === "approval"
              ? palette.statusError
              : entry.priority === "automation"
                ? palette.statusOk
                : palette.statusWarn;
          const badgeLabel =
            entry.priority === "approval"
              ? "APPROVAL"
              : entry.priority === "automation"
                ? "AUTOMATION"
                : "RUNNING";
          return (
            <Pressable
              key={entry.id}
              style={[styles.card, { backgroundColor: palette.cardBg, borderColor: palette.border }]}
              onPress={() => onOpenEntry(entry)}
            >
              <View style={styles.row}>
                <Text style={[styles.badge, { color: badgeColor }]}>{badgeLabel}</Text>
                <Text style={[styles.host, { color: palette.textSecondary }]}>{entry.hostName}</Text>
              </View>
              <Text style={[styles.title, { color: palette.textPrimary }]}>{entry.title}</Text>
              <Text style={[styles.subtitle, { color: palette.textSecondary }]} numberOfLines={2}>
                {entry.subtitle}
              </Text>
            </Pressable>
          );
        })
      )}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1 },
  content: { padding: 16, gap: 10 },
  heading: { fontSize: 18, fontWeight: "600", marginBottom: 4 },
  empty: { fontSize: 13, lineHeight: 20 },
  card: { padding: 12, borderRadius: 12, borderWidth: 1, gap: 4 },
  row: { flexDirection: "row", justifyContent: "space-between", alignItems: "center" },
  badge: { fontSize: 11, fontWeight: "700", letterSpacing: 0.4 },
  host: { fontSize: 11 },
  title: { fontSize: 15, fontWeight: "600" },
  subtitle: { fontSize: 13 },
});
