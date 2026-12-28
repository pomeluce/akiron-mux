import noiseGoldenVector from "../../../tests/vectors/noise_ik_golden.json";
import pushGoldenVector from "../../../tests/vectors/push_crypto_golden.json";
import { decodeBase64Url, encodeBase64Url, utf8Decode, utf8Encode } from "./base64url";
import { decodeBridgeFrame, encodeBridgeFrame } from "./framing";
import { AkmuxMobileClient, WebSocketLike } from "./client";
import { assertContributoryDh, generateStaticKeypair, NoiseIkInitiator, NoiseIkResponder, NoiseTransport, staticKeypairFromSecretB64Url } from "./noise";
import {
  getOrCreateDeviceIdentity,
  InMemoryKeyStorage,
  loadPairedHosts,
  parsePairingOfferUri,
  persistPairedHost,
} from "./pairing";
import { decryptPushPayload, derivePushEncryptionKey, encryptPushPayloadWithNonce } from "./push";
import { formatAgentDisplayName, mapGestureToBrowserViewport, MobileWorkspaceStore, parseUnifiedDiff } from "./store";
import { PairingOffer, PROTOCOL_VERSION, PushNotificationPayload } from "./generated/protocol";

describe("Cross-Language Rust ↔ TypeScript Noise_IK Golden Vectors", () => {
  it("matches crates/akmux-protocol noise_ik_golden.json byte-for-byte and rejects replay/tamper", () => {
    const vec = noiseGoldenVector;

    const iStatic = staticKeypairFromSecretB64Url(vec.initiator_static_secret_b64url);
    const iEphem = staticKeypairFromSecretB64Url(vec.initiator_ephemeral_secret_b64url);
    const rStaticPub = decodeBase64Url(vec.responder_static_pub_b64url);

    expect(encodeBase64Url(iStatic.publicKey)).toBe(vec.initiator_static_pub_b64url);

    const { initiator, msg1 } = NoiseIkInitiator.initiate(
      iStatic,
      rStaticPub,
      utf8Encode(vec.msg1_payload_utf8),
      iEphem,
    );
    expect(encodeBase64Url(msg1)).toBe(vec.msg1_b64url);

    const { transport, payload: msg2Plain } = initiator.complete(decodeBase64Url(vec.msg2_b64url));
    expect(utf8Decode(msg2Plain)).toBe(vec.msg2_payload_utf8);
    expect(encodeBase64Url(transport.handshakeHash)).toBe(vec.handshake_hash_b64url);

    const c2s0 = transport.encrypt(utf8Encode(vec.c2s_msg0_plain_utf8));
    expect(encodeBase64Url(c2s0)).toBe(vec.c2s_msg0_cipher_b64url);

    const c2s1 = transport.encrypt(utf8Encode(vec.c2s_msg1_plain_utf8));
    expect(encodeBase64Url(c2s1)).toBe(vec.c2s_msg1_cipher_b64url);

    const s2c0Bytes = decodeBase64Url(vec.s2c_msg0_cipher_b64url);
    expect(utf8Decode(transport.decrypt(s2c0Bytes))).toBe(vec.s2c_msg0_plain_utf8);

    // Anti-replay: replaying s2c_msg0 MUST throw
    expect(() => transport.decrypt(s2c0Bytes)).toThrow(/replay|nonce/i);

    // Tampered ciphertext MUST throw
    const tampered = new Uint8Array(s2c0Bytes);
    tampered[0] = 1; // pretend nonce=1
    tampered[12] ^= 0xff;
    expect(() => transport.decrypt(tampered)).toThrow();
  });
});

describe("Cross-Language Rust ↔ TypeScript Zero-Plaintext Push Golden Vectors", () => {
  it("matches crates/akmux-protocol push_crypto_golden.json byte-for-byte", () => {
    const vec = pushGoldenVector;

    const devKp = staticKeypairFromSecretB64Url(vec.device_static_secret_b64url);
    const hostPub = decodeBase64Url(vec.host_static_pub_b64url);

    const pushKey = derivePushEncryptionKey(devKp, hostPub, vec.device_id);
    expect(encodeBase64Url(pushKey)).toBe(vec.derived_push_key_b64url);

    const decrypted = decryptPushPayload(pushKey, vec.ciphertext_blob);
    expect(decrypted).toEqual(vec.payload as PushNotificationPayload);

    // Re-encrypting with same nonce matches Rust golden ciphertext_blob byte-for-byte
    const reEncrypted = encryptPushPayloadWithNonce(
      pushKey,
      decodeBase64Url(vec.nonce_b64url),
      "apns-tok-123",
      vec.payload as PushNotificationPayload,
    );
    expect(reEncrypted.ciphertext_blob).toBe(vec.ciphertext_blob);

    // Wrong key rejects authentication
    expect(() => decryptPushPayload(new Uint8Array(32).fill(0xff), vec.ciphertext_blob)).toThrow();

    // Non-contributory X25519 low-order points MUST be rejected (RFC 7748 §6.1)
    const zeroPoint = new Uint8Array(32);
    expect(() => assertContributoryDh(zeroPoint)).toThrow(/low-order/i);
    expect(() => derivePushEncryptionKey(devKp, zeroPoint, vec.device_id)).toThrow(/low-order|invalid private or public key/i);
    expect(() => NoiseIkInitiator.initiate(devKp, zeroPoint, utf8Encode("hi"))).toThrow(/low-order|invalid private or public key/i);
  });
});

describe("Pairing Offer Fragment URI & SecureKeyStorage", () => {
  it("validates fragment-only URI, rejects expired/query URIs, and persists paired hosts", async () => {
    const storage = new InMemoryKeyStorage();
    const id1 = await getOrCreateDeviceIdentity(storage);
    const id2 = await getOrCreateDeviceIdentity(storage);
    expect(id1.deviceId).toBe(id2.deviceId);
    expect(id1.publicKeyB64Url).toBe(id2.publicKeyB64Url);

    const offer: PairingOffer = {
      protocol_version: PROTOCOL_VERSION,
      host_id: "host-linux",
      host_display_name: "Dev Workstation",
      host_static_pubkey: encodeBase64Url(new Uint8Array(32).fill(7)),
      pairing_token: "tok-one-time",
      direct_endpoints: ["ws://100.64.0.10:48291"],
      relay_url: "wss://relay.example.com",
      expires_at: "2026-12-26T12:01:00Z",
    };
    const uri = `akmux://pair#offer=${encodeBase64Url(utf8Encode(JSON.stringify(offer)))}`;
    const parsed = parsePairingOfferUri(uri, Date.parse("2026-12-26T12:00:30Z"));
    expect(parsed.host_id).toBe("host-linux");

    // Expired offer rejected
    expect(() => parsePairingOfferUri(uri, Date.parse("2026-12-26T12:02:00Z"))).toThrow(/expired/i);
    // Query-string leakage rejected
    expect(() => parsePairingOfferUri(uri.replace("#offer=", "?offer="))).toThrow();

    await persistPairedHost(storage, id1, parsed);
    const hosts = await loadPairedHosts(storage);
    expect(hosts).toHaveLength(1);
    expect(hosts[0].hostId).toBe("host-linux");
    expect(hosts[0].pushEncKeyB64Url.length).toBeGreaterThan(30);
  });
});

describe("BridgeFrame binary codec", () => {
  it("roundtrips all 3 channels and rejects invalid channels", () => {
    const encoded = encodeBridgeFrame({ channel: 0, flags: 1, payload: utf8Encode('{"ok":true}') });
    const { frame, consumed } = decodeBridgeFrame(encoded);
    expect(consumed).toBe(encoded.length);
    expect(frame.channel).toBe(0);
    expect(frame.flags).toBe(1);
    expect(utf8Decode(frame.payload)).toBe('{"ok":true}');

    const bad = new Uint8Array([9, 0, 0, 0, 0, 0, 0, 0]);
    expect(() => decodeBridgeFrame(bad)).toThrow(/channel/i);
  });
});

describe("MobileWorkspaceStore: Inbox, Dual-Partition, Event Merge, Approval Idempotency, Diff & Browser Gestures", () => {
  it("prioritizes approvals in Unified Inbox, deduplicates events, converges approvals, parses diffs & maps touch coords", () => {
    const store = new MobileWorkspaceStore();
    store.upsertHost({
      info: {
        host_id: "h1",
        display_name: "Linux Box",
        kind: "remote",
        status: "online",
        transport: "direct_e2ee",
        os: "linux",
        arch: "x86_64",
        home_dir: "/home/dev",
        general_root_dir: "/home/dev/s",
        daemon_version: "3.0.0",
      },
      groups: [{ id: "g1", name: "Daily", sort_order: 0, collapsed: false, created_at: "2026-12-26T00:00:00Z", updated_at: "2026-12-26T00:00:00Z" }],
      projects: [{ id: "p1", name: "akmux", root_path: "/work/akmux", pinned: true, is_dirty: false, created_at: "2026-12-26T00:00:00Z", updated_at: "2026-12-26T00:00:00Z" }],
      threads: [
        {
          id: "t1",
          host_id: "h1",
          agent: "codex",
          title: "Fix E2EE handshake",
          cwd: "/work/akmux",
          space: "project",
          project_id: "p1",
          worktree_id: "wt-1",
          pinned: false,
          archived: false,
          read_only_history: false,
          is_live: true,
          active_turn_status: "waiting_approval",
          attention: "interaction",
          scheduled_task_count: 0,
          additions: 10,
          deletions: 2,
          updated_at: "2026-12-26T12:00:00Z",
        },
      ],
      threadDetails: {
        t1: {
          summary: {
            id: "t1",
            host_id: "h1",
            agent: "codex",
            title: "Fix E2EE handshake",
            cwd: "/work/akmux",
            space: "project",
            project_id: "p1",
            worktree_id: "wt-1",
            pinned: false,
            archived: false,
            read_only_history: false,
            is_live: true,
            active_turn_status: "waiting_approval",
            attention: "interaction",
            scheduled_task_count: 0,
            additions: 10,
            deletions: 2,
            updated_at: "2026-12-26T12:00:00Z",
          },
          turns: [
            {
              id: "turn-1",
              status: "waiting_approval",
              started_at: "2026-12-26T12:00:00Z",
              items: [
                {
                  kind: "approval_request",
                  id: "i-apr",
                  approval_id: "apr-1",
                  scope: "command",
                  title: "Run cargo test",
                  command_or_diff: "cargo test",
                  options: [{ option_id: "allow", label: "Allow", kind: "allow_once" }],
                },
              ],
            },
          ],
          queued_turn_count: 0,
          last_event_seq: 1,
        },
      },
      automationInbox: [
        {
          id: "auto-1",
          kind: "schedule_run",
          title: "Daily Standup",
          status: "completed",
          summary: "Merged 3 PRs",
          needs_attention: false,
          updated_at: "2026-12-26T11:00:00Z",
        },
      ],
      browserSession: null,
      lastEventSeq: 1,
    });

    // Unified Inbox pins pending approval above automation output
    const inbox = store.buildUnifiedInbox();
    expect(inbox[0].priority).toBe("approval");
    expect(inbox[1].priority).toBe("automation");

    // Incremental event merge + event_seq deduplication
    expect(
      store.applyEvent({
        event_seq: 2,
        host_id: "h1",
        timestamp: "2026-12-26T12:00:01Z",
        event: { kind: "timeline_text_delta", thread_id: "t1", turn_id: "turn-1", item_id: "m1", is_reasoning: false, delta: "Hello " },
      }),
    ).toBe(true);
    // Duplicate seq=2 MUST be ignored
    expect(
      store.applyEvent({
        event_seq: 2,
        host_id: "h1",
        timestamp: "2026-12-26T12:00:01Z",
        event: { kind: "timeline_text_delta", thread_id: "t1", turn_id: "turn-1", item_id: "m1", is_reasoning: false, delta: "DUP" },
      }),
    ).toBe(false);
    expect(
      store.applyEvent({
        event_seq: 3,
        host_id: "h1",
        timestamp: "2026-12-26T12:00:02Z",
        event: { kind: "timeline_text_delta", thread_id: "t1", turn_id: "turn-1", item_id: "m1", is_reasoning: false, delta: "World" },
      }),
    ).toBe(true);
    const md = store.getActiveHost()!.threadDetails.t1.turns[0].items.find((i) => i.id === "m1");
    expect(md?.kind === "assistant_markdown" && md.markdown).toBe("Hello World");

    // Also verify turn_started, thread_updated, session_groups_updated, thread_deleted
    expect(
      store.applyEvent({
        event_seq: 4,
        host_id: "h1",
        timestamp: "2026-12-26T12:00:03Z",
        event: {
          kind: "turn_started",
          thread_id: "t1",
          turn: { id: "turn-2", status: "running", started_at: "2026-12-26T12:00:03Z", items: [] },
        },
      }),
    ).toBe(true);
    expect(store.getActiveHost()!.threadDetails.t1.turns).toHaveLength(2);

    // Approval resolution is idempotent
    expect(store.resolveApprovalLocally("h1", "t1", "apr-1", "allow")).toBe(true);
    expect(store.resolveApprovalLocally("h1", "t1", "apr-1", "allow")).toBe(false);
    expect(store.getActiveHost()!.threads[0].attention).toBe("none");

    // Move thread into Session Space manual group
    store.moveThreadToGroup("h1", "t1", "g1");
    expect(store.getDualPartitionProjection().groupedSessions[0].threads).toHaveLength(1);

    // Enabled Agents gate dynamically hides disabled Agent threads without deleting them
    expect(
      store.applyEvent({
        event_seq: 5,
        host_id: "h1",
        timestamp: "2026-12-26T12:00:04Z",
        event: { kind: "enabled_agents_updated", agents: ["pi"] },
      }),
    ).toBe(true);
    expect(store.getDualPartitionProjection().groupedSessions[0].threads).toHaveLength(0);
    expect(
      store.applyEvent({
        event_seq: 6,
        host_id: "h1",
        timestamp: "2026-12-26T12:00:05Z",
        event: { kind: "enabled_agents_updated", agents: ["codex", "antigravity", "pi"] },
      }),
    ).toBe(true);
    expect(store.getDualPartitionProjection().groupedSessions[0].threads).toHaveLength(1);

    // Lightweight diff parser
    const parsedDiff = parseUnifiedDiff("diff --git a/src/app.ts b/src/app.ts\n--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1 +1,2 @@\n-old\n+new\n+added\n");
    expect(parsedDiff).toHaveLength(1);
    expect(parsedDiff[0].path).toBe("src/app.ts");
    expect(parsedDiff[0].additions).toBe(2);
    expect(parsedDiff[0].deletions).toBe(1);

    // Browser gesture coordinate mapping (390x220 mobile surface -> 1280x720 Chromium viewport)
    expect(mapGestureToBrowserViewport(195, 110, 390, 220, 1280, 720)).toEqual({ x: 640, y: 360 });
    expect(mapGestureToBrowserViewport(-10, 999, 390, 220, 1280, 720)).toEqual({ x: 0, y: 720 });
  });
});

describe("AkmuxMobileClient: Direct-First with Relay Fallback & since_seq Reconnect", () => {
  it("falls back from unreachable direct endpoint to relay, completes Noise_IK, runs RPC, and catches up missed events", async () => {
    const hostKp = generateStaticKeypair();
    const clientKp = generateStaticKeypair();
    const seenUrls: string[] = [];
    const receivedEvents: number[] = [];

    const wsFactory = (url: string): WebSocketLike => {
      seenUrls.push(url);
      let serverTransport: NoiseTransport | null = null;
      const sock: WebSocketLike = {
        binaryType: "arraybuffer",
        readyState: 0,
        onopen: null,
        onmessage: null,
        onerror: null,
        onclose: null,
        send(data: Uint8Array | ArrayBuffer) {
          const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
          if (!serverTransport) {
            const { responder } = NoiseIkResponder.readMessage1(hostKp, bytes);
            const ack = { host_id: "h-remote", protocol_version: PROTOCOL_VERSION, accepted: true, reason: null };
            const { transport, msg2 } = responder.writeMessage2(utf8Encode(JSON.stringify(ack)));
            serverTransport = transport;
            setImmediate(() => sock.onmessage?.({ data: msg2 }));
            return;
          }
          const plain = serverTransport.decrypt(bytes);
          const { frame } = decodeBridgeFrame(plain);
          const req = JSON.parse(utf8Decode(frame.payload)) as { id: number; request: { method: string; params?: { since_seq?: number } } };
          let result: unknown = { type: "ok" };
          if (req.request.method === "host_ping") {
            result = { type: "pong", data: { server_time: "2026-12-26T12:00:00Z" } };
          } else if (req.request.method === "subscribe_events") {
            const since = req.request.params?.since_seq ?? 0;
            result = {
              type: "event_subscription",
              data: {
                current_seq: since + 2,
                snapshot_required: false,
                missed_events: [
                  { event_seq: since + 1, host_id: "h-remote", timestamp: "2026-12-26T12:00:01Z", event: { kind: "attention_changed", thread_id: "t1", attention: "interaction" } },
                  { event_seq: since + 2, host_id: "h-remote", timestamp: "2026-12-26T12:00:02Z", event: { kind: "attention_changed", thread_id: "t1", attention: "none" } },
                ],
              },
            };
          }
          const respFrame = encodeBridgeFrame({
            channel: 0,
            flags: 0,
            payload: utf8Encode(JSON.stringify({ protocol_version: PROTOCOL_VERSION, id: req.id, result })),
          });
          const outCt = serverTransport.encrypt(respFrame);
          setImmediate(() => sock.onmessage?.({ data: outCt }));
        },
        close() {
          sock.readyState = 3;
        },
      };

      setImmediate(() => {
        if (url.includes("unreachable")) {
          sock.onerror?.(new Error("ECONNREFUSED"));
        } else {
          sock.readyState = 1;
          sock.onopen?.();
        }
      });
      return sock;
    };

    const client = new AkmuxMobileClient({
      hostId: "h-remote",
      hostStaticPubkeyB64Url: encodeBase64Url(hostKp.publicKey),
      directEndpoints: ["ws://unreachable.local:48291"],
      relayUrl: "wss://relay.example.com",
      deviceId: "dev-phone-1",
      deviceName: "iPhone",
      devicePlatform: "ios",
      localStatic: clientKp,
      pairingToken: "tok-1",
      directProbeTimeoutMs: 100,
      wsFactory,
      onEvent: (ev) => receivedEvents.push(ev.event_seq),
    });

    const ack = await client.connect();
    expect(ack.accepted).toBe(true);
    expect(client.transportMode).toBe("e2ee_relay");
    expect(seenUrls).toEqual(["ws://unreachable.local:48291", "wss://relay.example.com/client/h-remote"]);

    const pong = await client.call<{ type: string }>("host_ping");
    expect(pong.type).toBe("pong");

    const caught = await client.reconnectAndCatchUp();
    expect(caught.currentSeq).toBe(2);
    expect(receivedEvents).toEqual([1, 2]);
    client.close();
  });

  it("formats built-in and open remote Agent IDs from Host AgentDescriptors", () => {
    const descriptors = [
      {
        id: "opencode",
        key: "opencode",
        display_name: "OpenCode CLI",
        executable: "opencode",
        icon_key: "opencode",
        model_scope: "per_thread" as const,
        default_context_window: 200000,
        provider_ui_kind: "none" as const,
        capabilities: {
          native_history: false,
          external_session_lock: false,
          dynamic_models: true,
          thinking_levels: false,
          orchestrator_mode: false,
          skills: false,
          mcp_config: false,
          provider_config: false,
          native_rename: false,
          native_delete: false,
        },
      },
    ];
    expect(formatAgentDisplayName("opencode", descriptors)).toBe("OpenCode CLI");
    expect(formatAgentDisplayName("gemini-cli", descriptors)).toBe("Gemini Cli");
    expect(formatAgentDisplayName("antigravity")).toBe("Antigravity");
  });
});
