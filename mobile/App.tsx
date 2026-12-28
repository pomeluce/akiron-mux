import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Platform, Pressable, SafeAreaView, StyleSheet, Text, useColorScheme, View } from "react-native";
import * as Notifications from "expo-notifications";
import { StatusBar } from "expo-status-bar";
import { AkmuxMobileClient } from "./src/sdk/client";
import { decodeBase64Url } from "./src/sdk/base64url";
import {
  AutomationInboxItem,
  BrowserSessionInfo,
  HostInfo,
  Project,
  SessionGroup,
  Thread,
  ThreadSummary,
} from "./src/sdk/generated/protocol";
import {
  createExpoSecureKeyStorage,
  getOrCreateDeviceIdentity,
  loadPairedHosts,
  PairedHostRecord,
  parsePairingOfferUri,
  persistPairedHost,
  removePairedHost,
} from "./src/sdk/pairing";
import { decryptPushPayload } from "./src/sdk/push";
import { MobileWorkspaceStore } from "./src/sdk/store";
import { BrowserPreviewScreen } from "./src/screens/BrowserPreviewScreen";
import { DiffReviewScreen } from "./src/screens/DiffReviewScreen";
import { InboxScreen } from "./src/screens/InboxScreen";
import { PairingScreen } from "./src/screens/PairingScreen";
import { WorkspaceScreen } from "./src/screens/WorkspaceScreen";
import { ThreadScreen } from "./src/screens/ThreadScreen";
import { getNeutralPalette } from "./src/theme";

type Tab = "inbox" | "workspace" | "thread" | "diff" | "browser" | "pair";

function bytesToStandardBase64(bytes: Uint8Array): string {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  let out = "";
  let i = 0;
  for (; i + 2 < bytes.length; i += 3) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
    out += alphabet[(n >>> 18) & 63] + alphabet[(n >>> 12) & 63] + alphabet[(n >>> 6) & 63] + alphabet[n & 63];
  }
  const rem = bytes.length - i;
  if (rem === 1) {
    const n = bytes[i] << 16;
    out += alphabet[(n >>> 18) & 63] + alphabet[(n >>> 12) & 63] + "==";
  } else if (rem === 2) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8);
    out += alphabet[(n >>> 18) & 63] + alphabet[(n >>> 12) & 63] + alphabet[(n >>> 6) & 63] + "=";
  }
  return out;
}

export default function App() {
  const scheme = useColorScheme();
  const palette = useMemo(() => getNeutralPalette(scheme), [scheme]);
  const storage = useMemo(() => createExpoSecureKeyStorage(), []);
  const storeRef = useRef(new MobileWorkspaceStore());
  const clientRef = useRef<AkmuxMobileClient | null>(null);
  const reconnectTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const [tab, setTab] = useState<Tab>("inbox");
  const [pairedHosts, setPairedHosts] = useState<PairedHostRecord[]>([]);
  const [activeHostId, setActiveHostId] = useState<string | null>(null);
  const [activeThreadId, setActiveThreadId] = useState<string | null>(null);
  const [diffPatch, setDiffPatch] = useState("");
  const [latestFrame, setLatestFrame] = useState<string | null>(null);
  const [, setTick] = useState(0);

  const bump = useCallback(() => setTick((t) => t + 1), []);

  /** Hydrates `MobileWorkspaceStore` from a freshly connected E2EE `AkmuxMobileClient`. */
  const hydrateHostSnapshot = useCallback(
    async (client: AkmuxMobileClient) => {
      const [infoRes, groupsRes, projectsRes, threadsRes, autoRes, browserRes] = await Promise.all([
        client.call<{ data: HostInfo }>("host_get_info"),
        client.call<{ data: SessionGroup[] }>("list_session_groups"),
        client.call<{ data: Project[] }>("list_projects"),
        client.call<{ data: ThreadSummary[] }>("list_threads", { include_archived: false }),
        client.call<{ data: AutomationInboxItem[] }>("list_automation_inbox"),
        client.call<{ data: BrowserSessionInfo[] }>("list_browser_sessions"),
      ]);
      const info = infoRes.data;
      storeRef.current.upsertHost({
        info,
        groups: groupsRes.data ?? [],
        projects: projectsRes.data ?? [],
        threads: threadsRes.data ?? [],
        threadDetails: {},
        automationInbox: autoRes.data ?? [],
        browserSession: browserRes.data?.[0] ?? null,
        lastEventSeq: client.lastSeq,
      });
      storeRef.current.switchHost(info.host_id);
      setActiveHostId(info.host_id);
      bump();
    },
    [bump],
  );

  /** Connects to an already-paired Host over Direct-First + Relay Fallback with auto-reconnect & live LowBinary frames. */
  const connectPairedHost = useCallback(
    async (record: PairedHostRecord, pairingToken?: string | null) => {
      if (reconnectTimerRef.current) {
        clearTimeout(reconnectTimerRef.current);
        reconnectTimerRef.current = null;
      }
      const identity = await getOrCreateDeviceIdentity(storage);
      const client = new AkmuxMobileClient({
        hostId: record.hostId,
        hostStaticPubkeyB64Url: record.hostStaticPubkeyB64Url,
        directEndpoints: record.directEndpoints,
        relayUrl: record.relayUrl ?? null,
        deviceId: identity.deviceId,
        deviceName: Platform.OS === "ios" ? "iPhone" : "Android",
        devicePlatform: Platform.OS === "ios" ? "ios" : "android",
        localStatic: identity.keypair,
        pairingToken: pairingToken ?? null,
        onEvent: (env) => {
          if (storeRef.current.applyEvent(env)) bump();
        },
        onBinaryFrame: (frameBytes) => {
          setLatestFrame(bytesToStandardBase64(frameBytes));
        },
        onDisconnect: () => {
          if (clientRef.current !== client) return;
          reconnectTimerRef.current = setTimeout(() => {
            void client.reconnectAndCatchUp().catch(() => {
              // Retry silently on next user action or timer
            });
          }, 1500);
        },
      });
      await client.connect();
      clientRef.current?.close();
      clientRef.current = client;
      setLatestFrame(null);
      await hydrateHostSnapshot(client);
      return { client, identity };
    },
    [bump, hydrateHostSnapshot, storage],
  );

  const openThreadDetail = useCallback(
    async (threadId: string) => {
      setActiveThreadId(threadId);
      setTab("thread");
      const client = clientRef.current;
      const host = storeRef.current.getActiveHost();
      if (!client || !host) return;
      try {
        const res = await client.call<{ data: Thread }>("get_thread", { thread_id: threadId });
        if (res?.data) {
          host.threadDetails[threadId] = res.data;
          bump();
        }
      } catch {
        // Keep existing cached thread detail if offline
      }
    },
    [bump],
  );

  useEffect(() => {
    void (async () => {
      const hosts = await loadPairedHosts(storage);
      setPairedHosts(hosts);
      if (hosts.length > 0) {
        setActiveHostId(hosts[0].hostId);
        try {
          await connectPairedHost(hosts[0]);
        } catch {
          // Stay usable offline / switchable in PairingScreen
        }
      } else {
        setTab("pair");
      }
    })();

    // Decrypt zero-plaintext push envelopes locally and deep-link to target thread/approval
    const sub = Notifications.addNotificationResponseReceivedListener(async (response) => {
      const data = response.notification.request.content.data as { ciphertext_blob?: string };
      if (!data?.ciphertext_blob) return;
      const hosts = await loadPairedHosts(storage);
      for (const h of hosts) {
        try {
          const payload = decryptPushPayload(decodeBase64Url(h.pushEncKeyB64Url), data.ciphertext_blob);
          await connectPairedHost(h).catch(() => undefined);
          if (payload.thread_id) {
            await openThreadDetail(payload.thread_id);
          }
          break;
        } catch {
          // Try next paired host's push key
        }
      }
    });
    return () => {
      sub.remove();
      if (reconnectTimerRef.current) clearTimeout(reconnectTimerRef.current);
      clientRef.current?.close();
    };
  }, [connectPairedHost, openThreadDetail, storage]);

  const handlePairUri = async (uri: string) => {
    const offer = parsePairingOfferUri(uri);
    const identity = await getOrCreateDeviceIdentity(storage);
    const record = await persistPairedHost(storage, identity, offer);
    const { client } = await connectPairedHost(record, offer.pairing_token);

    // Register push token over the newly authenticated E2EE session if permission granted
    try {
      const perm = await Notifications.requestPermissionsAsync();
      if (perm.granted) {
        const tok = await Notifications.getDevicePushTokenAsync();
        await client.call("register_device_push_token", {
          device_id: identity.deviceId,
          push_token: String(tok.data),
        });
      }
    } catch {
      // Push token registration is optional in simulator / offline environments
    }

    const hosts = await loadPairedHosts(storage);
    setPairedHosts(hosts);
    setTab("workspace");
  };

  const activeHost = storeRef.current.getActiveHost();
  const activeThread = activeHost && activeThreadId ? activeHost.threadDetails[activeThreadId] ?? null : null;
  const projection = storeRef.current.getDualPartitionProjection();

  return (
    <SafeAreaView style={[styles.root, { backgroundColor: palette.canvasBg }]}>
      <StatusBar style={palette.isDark ? "light" : "dark"} />
      <View style={styles.body}>
        {tab === "inbox" && (
          <InboxScreen
            palette={palette}
            entries={storeRef.current.buildUnifiedInbox()}
            onOpenEntry={(entry) => {
              if (entry.threadId) {
                void openThreadDetail(entry.threadId);
              }
            }}
          />
        )}
        {tab === "workspace" && (
          <WorkspaceScreen
            palette={palette}
            hostName={activeHost?.info.display_name ?? "No Host Connected"}
            enabledAgents={activeHost?.info.enabled_agents ?? ["codex", "antigravity", "pi"]}
            pinnedSessions={projection.pinnedSessions}
            groupedSessions={projection.groupedSessions}
            ungroupedSessions={projection.ungroupedSessions}
            projectBuckets={projection.projectBuckets}
            discoveredThreads={projection.discoveredThreads}
            onSelectThread={(tid) => void openThreadDetail(tid)}
            onCreateThread={(agent) => {
              void clientRef.current
                ?.call<{ data: Thread }>("create_thread", { agent, space: "session" })
                .then((res) => {
                  if (res?.data && activeHost) {
                    activeHost.threads.unshift(res.data.summary);
                    activeHost.threadDetails[res.data.summary.id] = res.data;
                    setActiveThreadId(res.data.summary.id);
                    setTab("thread");
                    bump();
                  }
                });
            }}
            onMoveThreadToGroup={(tid, gid) => {
              if (activeHostId) {
                storeRef.current.moveThreadToGroup(activeHostId, tid, gid);
                void clientRef.current?.call("move_thread_to_group", { thread_id: tid, group_id: gid });
                bump();
              }
            }}
          />
        )}
        {tab === "thread" && activeThread && (
          <ThreadScreen
            palette={palette}
            thread={activeThread}
            onSendTurn={(text) => {
              void clientRef.current?.call("send_turn", { thread_id: activeThread.summary.id, text });
            }}
            onResolveApproval={(approvalId, optionId) => {
              if (!activeHostId) return;
              if (storeRef.current.resolveApprovalLocally(activeHostId, activeThread.summary.id, approvalId, optionId)) {
                void clientRef.current?.call("respond_approval", {
                  thread_id: activeThread.summary.id,
                  approval_id: approvalId,
                  decision: { option_id: optionId },
                });
                bump();
              }
            }}
            onOpenDiff={() => {
              void clientRef.current
                ?.call<{ data?: { patch_unified?: string } }>("get_git_diff", { cwd: activeThread.summary.cwd })
                .then((res) => {
                  setDiffPatch(res?.data?.patch_unified ?? "");
                  setTab("diff");
                });
            }}
            onOpenBrowser={() => setTab("browser")}
          />
        )}
        {tab === "diff" && (
          <DiffReviewScreen
            palette={palette}
            patchUnified={diffPatch}
            onSendFeedback={(filePath, feedback) => {
              if (activeThread) {
                void clientRef.current?.call("send_turn", {
                  thread_id: activeThread.summary.id,
                  text: `Review comment on \`${filePath}\`: ${feedback}`,
                });
                setTab("thread");
              }
            }}
          />
        )}
        {tab === "browser" && (
          <BrowserPreviewScreen
            palette={palette}
            session={activeHost?.browserSession ?? null}
            latestFrameBase64={latestFrame}
            onToggleTakeover={() => {
              const sess = activeHost?.browserSession;
              if (sess) {
                void clientRef.current?.call("browser_set_takeover", {
                  session_id: sess.session_id,
                  human_takeover: !sess.human_takeover,
                });
              }
            }}
            onTapRemote={(x, y) => {
              const sess = activeHost?.browserSession;
              if (sess) {
                void clientRef.current?.call("browser_dispatch_input", {
                  session_id: sess.session_id,
                  input: { kind: "mouse_click", x, y, button: "left" },
                });
              }
            }}
            onScrollRemote={(deltaY) => {
              const sess = activeHost?.browserSession;
              if (sess) {
                void clientRef.current?.call("browser_dispatch_input", {
                  session_id: sess.session_id,
                  input: { kind: "mouse_wheel", x: 200, y: 200, delta_x: 0, delta_y: deltaY },
                });
              }
            }}
          />
        )}
        {tab === "pair" && (
          <PairingScreen
            palette={palette}
            pairedHosts={pairedHosts}
            activeHostId={activeHostId}
            onPairUri={handlePairUri}
            onSelectHost={(hid) => {
              const rec = pairedHosts.find((h) => h.hostId === hid);
              if (rec) {
                void connectPairedHost(rec).then(() => setTab("workspace"));
              }
            }}
            onRemoveHost={(hid) => {
              void removePairedHost(storage, hid).then(() => loadPairedHosts(storage)).then(setPairedHosts);
            }}
          />
        )}
      </View>

      <View style={[styles.tabBar, { backgroundColor: palette.surfaceBg, borderTopColor: palette.border }]}>
        {(
          [
            ["inbox", "Inbox"],
            ["workspace", "Workspace"],
            ["diff", "Diff"],
            ["browser", "Browser"],
            ["pair", "Hosts"],
          ] as Array<[Tab, string]>
        ).map(([key, label]) => (
          <Pressable key={key} style={styles.tabBtn} onPress={() => setTab(key)}>
            <Text style={{ color: tab === key ? palette.textPrimary : palette.textSecondary, fontWeight: tab === key ? "700" : "400", fontSize: 12 }}>
              {label}
            </Text>
          </Pressable>
        ))}
      </View>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1 },
  body: { flex: 1 },
  tabBar: { flexDirection: "row", borderTopWidth: 1, paddingVertical: 10 },
  tabBtn: { flex: 1, alignItems: "center" },
});
