import React, { useMemo, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { parseUnifiedDiff } from "../sdk/store";
import { MobileNeutralPalette } from "../theme";

interface DiffReviewScreenProps {
  palette: MobileNeutralPalette;
  patchUnified: string;
  onSendFeedback: (filePath: string, feedback: string) => void;
}

export function DiffReviewScreen({ palette, patchUnified, onSendFeedback }: DiffReviewScreenProps) {
  const files = useMemo(() => parseUnifiedDiff(patchUnified), [patchUnified]);
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [feedback, setFeedback] = useState("");
  const [selectedFile, setSelectedFile] = useState<string | null>(null);

  return (
    <View style={[styles.container, { backgroundColor: palette.canvasBg }]}>
      <ScrollView contentContainerStyle={styles.content}>
        <Text style={[styles.heading, { color: palette.textPrimary }]}>Diff Review ({files.length} files)</Text>
        {files.map((file) => {
          const isCollapsed = Boolean(collapsed[file.path]);
          return (
            <View key={file.path} style={[styles.fileCard, { borderColor: palette.border, backgroundColor: palette.surfaceBg }]}>
              <Pressable
                style={styles.fileHeader}
                onPress={() => setCollapsed((prev) => ({ ...prev, [file.path]: !prev[file.path] }))}
              >
                <Text style={[styles.filePath, { color: palette.textPrimary }]} numberOfLines={1}>
                  {isCollapsed ? "▸ " : "▾ "}
                  {file.path}
                </Text>
                <Text style={{ fontSize: 12, color: palette.textSecondary }}>
                  +{file.additions} -{file.deletions}
                </Text>
              </Pressable>
              {!isCollapsed && (
                <View style={styles.lines}>
                  {file.lines.map((line, idx) => (
                    <Text
                      key={idx}
                      style={[
                        styles.codeLine,
                        {
                          color: palette.textPrimary,
                          backgroundColor:
                            line.kind === "add"
                              ? palette.diffAddBg
                              : line.kind === "del"
                                ? palette.diffDelBg
                                : "transparent",
                        },
                      ]}
                    >
                      {line.text}
                    </Text>
                  ))}
                  <Pressable onPress={() => setSelectedFile(file.path)} style={{ marginTop: 6 }}>
                    <Text style={{ fontSize: 12, color: palette.statusOk }}>Comment on {file.path}</Text>
                  </Pressable>
                </View>
              )}
            </View>
          );
        })}
      </ScrollView>

      {selectedFile && (
        <View style={[styles.replyBar, { borderTopColor: palette.border, backgroundColor: palette.surfaceBg }]}>
          <TextInput
            value={feedback}
            onChangeText={setFeedback}
            placeholder={`Review feedback for ${selectedFile}…`}
            placeholderTextColor={palette.textSecondary}
            style={[styles.input, { color: palette.textPrimary, backgroundColor: palette.canvasBg, borderColor: palette.border }]}
          />
          <Pressable
            style={[styles.sendBtn, { backgroundColor: palette.primaryBtnBg }]}
            onPress={() => {
              if (!feedback.trim()) return;
              onSendFeedback(selectedFile, feedback.trim());
              setFeedback("");
              setSelectedFile(null);
            }}
          >
            <Text style={{ color: palette.primaryBtnFg, fontWeight: "600", fontSize: 12 }}>Send</Text>
          </Pressable>
        </View>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1 },
  content: { padding: 14, gap: 10 },
  heading: { fontSize: 17, fontWeight: "600" },
  fileCard: { borderRadius: 10, borderWidth: 1, overflow: "hidden" },
  fileHeader: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", padding: 10 },
  filePath: { flex: 1, fontSize: 13, fontWeight: "600" },
  lines: { paddingHorizontal: 8, paddingBottom: 8 },
  codeLine: { fontFamily: "monospace", fontSize: 11, paddingVertical: 1, paddingHorizontal: 4 },
  replyBar: { flexDirection: "row", padding: 10, borderTopWidth: 1, gap: 8, alignItems: "center" },
  input: { flex: 1, borderWidth: 1, borderRadius: 8, paddingHorizontal: 10, paddingVertical: 8, fontSize: 13 },
  sendBtn: { paddingHorizontal: 14, paddingVertical: 9, borderRadius: 8 },
});
