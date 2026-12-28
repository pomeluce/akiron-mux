import React, { useState } from "react";
import { Image, LayoutChangeEvent, Pressable, StyleSheet, Text, View } from "react-native";
import { BrowserSessionInfo } from "../sdk/generated/protocol";
import { mapGestureToBrowserViewport } from "../sdk/store";
import { MobileNeutralPalette } from "../theme";

interface BrowserPreviewScreenProps {
  palette: MobileNeutralPalette;
  session: BrowserSessionInfo | null;
  latestFrameBase64: string | null;
  onToggleTakeover: () => void;
  onTapRemote: (x: number, y: number) => void;
  onScrollRemote: (deltaY: number) => void;
}

export function BrowserPreviewScreen({
  palette,
  session,
  latestFrameBase64,
  onToggleTakeover,
  onTapRemote,
  onScrollRemote,
}: BrowserPreviewScreenProps) {
  const [surface, setSurface] = useState({ width: 390, height: 260 });

  const handleLayout = (ev: LayoutChangeEvent) => {
    const { width, height } = ev.nativeEvent.layout;
    setSurface({ width, height });
  };

  const remoteDims =
    session?.viewport === "mobile"
      ? { w: 390, h: 844 }
      : session?.viewport === "tablet"
        ? { w: 768, h: 1024 }
        : { w: 1280, h: 720 };

  return (
    <View style={[styles.container, { backgroundColor: palette.canvasBg }]}>
      <View style={[styles.toolbar, { borderBottomColor: palette.border }]}>
        <Text style={[styles.url, { color: palette.textPrimary }]} numberOfLines={1}>
          {session?.tabs.find((t) => t.active)?.url ?? "No active browser session"}
        </Text>
        <Pressable
          style={[
            styles.btn,
            { backgroundColor: session?.human_takeover ? palette.statusWarn : palette.primaryBtnBg },
          ]}
          onPress={onToggleTakeover}
        >
          <Text style={{ color: palette.primaryBtnFg, fontSize: 12, fontWeight: "600" }}>
            {session?.human_takeover ? "Release" : "Take Control"}
          </Text>
        </Pressable>
      </View>

      <Pressable
        style={[styles.viewport, { backgroundColor: palette.surfaceBg, borderColor: palette.border }]}
        onLayout={handleLayout}
        onPress={(ev) => {
          const mapped = mapGestureToBrowserViewport(
            ev.nativeEvent.locationX,
            ev.nativeEvent.locationY,
            surface.width,
            surface.height,
            remoteDims.w,
            remoteDims.h,
          );
          onTapRemote(mapped.x, mapped.y);
        }}
      >
        {latestFrameBase64 ? (
          <Image
            source={{ uri: `data:image/jpeg;base64,${latestFrameBase64}` }}
            style={styles.frame}
            resizeMode="contain"
          />
        ) : (
          <Text style={{ color: palette.textSecondary, fontSize: 13 }}>
            Waiting for live Host Chromium screencast frame…
          </Text>
        )}
      </Pressable>

      <View style={styles.scrollBar}>
        <Pressable style={[styles.scrollBtn, { borderColor: palette.border }]} onPress={() => onScrollRemote(-240)}>
          <Text style={{ color: palette.textPrimary }}>↑ Scroll Up</Text>
        </Pressable>
        <Pressable style={[styles.scrollBtn, { borderColor: palette.border }]} onPress={() => onScrollRemote(240)}>
          <Text style={{ color: palette.textPrimary }}>↓ Scroll Down</Text>
        </Pressable>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, padding: 12, gap: 10 },
  toolbar: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", paddingBottom: 10, borderBottomWidth: 1, gap: 8 },
  url: { flex: 1, fontSize: 12 },
  btn: { paddingHorizontal: 12, paddingVertical: 7, borderRadius: 8 },
  viewport: { flex: 1, borderRadius: 12, borderWidth: 1, overflow: "hidden", alignItems: "center", justifyContent: "center" },
  frame: { width: "100%", height: "100%" },
  scrollBar: { flexDirection: "row", gap: 10 },
  scrollBtn: { flex: 1, paddingVertical: 10, borderRadius: 8, borderWidth: 1, alignItems: "center" },
});
