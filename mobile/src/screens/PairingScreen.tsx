import React, { useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { CameraView, useCameraPermissions } from "expo-camera";
import { PairedHostRecord } from "../sdk/pairing";
import { MobileNeutralPalette } from "../theme";

interface PairingScreenProps {
  palette: MobileNeutralPalette;
  pairedHosts: PairedHostRecord[];
  activeHostId: string | null;
  onPairUri: (uri: string) => Promise<void>;
  onSelectHost: (hostId: string) => void;
  onRemoveHost: (hostId: string) => void;
}

export function PairingScreen({
  palette,
  pairedHosts,
  activeHostId,
  onPairUri,
  onSelectHost,
  onRemoveHost,
}: PairingScreenProps) {
  const [permission, requestPermission] = useCameraPermissions();
  const [scanning, setScanning] = useState(false);
  const [manualUri, setManualUri] = useState("");
  const [status, setStatus] = useState<string | null>(null);

  const handlePair = async (uri: string) => {
    try {
      setStatus("Handshaking via Noise_IK E2EE…");
      await onPairUri(uri);
      setManualUri("");
      setScanning(false);
      setStatus("Paired securely.");
    } catch (err) {
      setStatus(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <ScrollView style={[styles.container, { backgroundColor: palette.canvasBg }]} contentContainerStyle={styles.content}>
      <Text style={[styles.heading, { color: palette.textPrimary }]}>Pair Host (Noise_IK E2EE)</Text>
      <Text style={[styles.sub, { color: palette.textSecondary }]}>
        Scan the 60-second QR code from AkironMux Desktop → Settings → Hosts &amp; Remote.
      </Text>

      <Pressable
        style={[styles.primaryBtn, { backgroundColor: palette.primaryBtnBg }]}
        onPress={async () => {
          if (!permission?.granted) {
            const res = await requestPermission();
            if (!res.granted) {
              setStatus("Camera permission required to scan QR codes.");
              return;
            }
          }
          setScanning((prev) => !prev);
        }}
      >
        <Text style={{ color: palette.primaryBtnFg, fontWeight: "600" }}>
          {scanning ? "Close QR Camera" : "Scan Pairing QR Code"}
        </Text>
      </Pressable>

      {scanning && permission?.granted && (
        <View style={[styles.cameraBox, { borderColor: palette.border }]}>
          <CameraView
            style={styles.camera}
            barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
            onBarcodeScanned={({ data }) => {
              if (data.startsWith("akmux://pair#offer=")) {
                setScanning(false);
                void handlePair(data);
              }
            }}
          />
        </View>
      )}

      <View style={[styles.card, { backgroundColor: palette.cardBg, borderColor: palette.border }]}>
        <Text style={[styles.label, { color: palette.textPrimary }]}>Or paste akmux://pair#offer=... URI</Text>
        <TextInput
          value={manualUri}
          onChangeText={setManualUri}
          placeholder="akmux://pair#offer=..."
          placeholderTextColor={palette.textSecondary}
          style={[styles.input, { borderColor: palette.border, color: palette.textPrimary, backgroundColor: palette.canvasBg }]}
          autoCapitalize="none"
          autoCorrect={false}
        />
        <Pressable
          style={[styles.secondaryBtn, { borderColor: palette.border }]}
          onPress={() => void handlePair(manualUri)}
        >
          <Text style={{ color: palette.textPrimary, fontWeight: "500" }}>Pair &amp; Connect</Text>
        </Pressable>
      </View>

      {status && <Text style={[styles.status, { color: palette.textSecondary }]}>{status}</Text>}

      <Text style={[styles.sectionTitle, { color: palette.textPrimary }]}>Paired Hosts ({pairedHosts.length})</Text>
      {pairedHosts.map((host) => {
        const selected = host.hostId === activeHostId;
        return (
          <View
            key={host.hostId}
            style={[
              styles.hostRow,
              {
                backgroundColor: selected ? palette.cardBg : palette.surfaceBg,
                borderColor: palette.border,
              },
            ]}
          >
            <Pressable style={styles.hostInfo} onPress={() => onSelectHost(host.hostId)}>
              <Text style={[styles.hostName, { color: palette.textPrimary }]}>
                {selected ? "● " : "○ "}
                {host.displayName}
              </Text>
              <Text style={[styles.hostMeta, { color: palette.textSecondary }]}>
                {host.directEndpoints.length > 0 ? "Direct-First" : "Relay"}
                {host.relayUrl ? " + Relay Fallback" : ""}
              </Text>
            </Pressable>
            <Pressable onPress={() => onRemoveHost(host.hostId)}>
              <Text style={{ color: palette.statusError, fontSize: 12, fontWeight: "600" }}>Remove</Text>
            </Pressable>
          </View>
        );
      })}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1 },
  content: { padding: 16, gap: 12 },
  heading: { fontSize: 18, fontWeight: "600" },
  sub: { fontSize: 13, lineHeight: 18 },
  primaryBtn: { paddingVertical: 12, paddingHorizontal: 16, borderRadius: 10, alignItems: "center" },
  secondaryBtn: { paddingVertical: 10, borderRadius: 8, borderWidth: 1, alignItems: "center" },
  cameraBox: { height: 240, borderRadius: 12, overflow: "hidden", borderWidth: 1 },
  camera: { flex: 1 },
  card: { padding: 12, borderRadius: 12, borderWidth: 1, gap: 8 },
  label: { fontSize: 13, fontWeight: "500" },
  input: { borderWidth: 1, borderRadius: 8, padding: 10, fontSize: 13 },
  status: { fontSize: 12 },
  sectionTitle: { fontSize: 15, fontWeight: "600", marginTop: 8 },
  hostRow: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", padding: 12, borderRadius: 10, borderWidth: 1 },
  hostInfo: { flex: 1, gap: 2 },
  hostName: { fontSize: 14, fontWeight: "600" },
  hostMeta: { fontSize: 12 },
});
