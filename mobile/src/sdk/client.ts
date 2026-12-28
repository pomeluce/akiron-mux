/**
 * Expo Mobile E2EE Transport Client (`PLAN.md` Step 3.4.2):
 * - Direct-First with Relay Fallback over WebSocket
 * - `Noise_IK_25519_ChaChaPoly_SHA256` handshake + encrypted 3-channel BridgeFrame framing
 * - `RpcId` correlation + live `NormalEvent` / `LowBinary` dispatch
 * - Automatic `since_seq` reconnect catch-up
 */

import {
  NoiseClientHelloPayload,
  NoiseServerAckPayload,
  PROTOCOL_VERSION,
  RpcEventEnvelope,
  TransportMode,
} from "./generated/protocol";
import { decodeBase64Url, utf8Decode, utf8Encode } from "./base64url";
import { decodeBridgeFrame, encodeBridgeFrame } from "./framing";
import { NoiseIkInitiator, NoiseTransport, StaticKeypair } from "./noise";

export interface WebSocketLike {
  binaryType: string;
  readyState: number;
  send(data: Uint8Array | ArrayBuffer): void;
  close(): void;
  onopen: (() => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  onclose: (() => void) | null;
}

export type WebSocketFactory = (url: string) => WebSocketLike;

export interface MobileClientOptions {
  hostId: string;
  hostStaticPubkeyB64Url: string;
  directEndpoints: string[];
  relayUrl?: string | null;
  deviceId: string;
  deviceName: string;
  devicePlatform: "ios" | "android";
  localStatic: StaticKeypair;
  pairingToken?: string | null;
  directProbeTimeoutMs?: number;
  wsFactory?: WebSocketFactory;
  onEvent?: (event: RpcEventEnvelope) => void;
  onBinaryFrame?: (payload: Uint8Array) => void;
  onDisconnect?: () => void;
}

interface PendingRpc {
  resolve: (val: unknown) => void;
  reject: (err: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

function normalizeWsUrl(ep: string): string {
  if (ep.startsWith("ws://") || ep.startsWith("wss://")) return ep;
  return `ws://${ep}`;
}

function toUint8Array(data: unknown): Uint8Array {
  if (data instanceof Uint8Array) return data;
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  throw new Error("Expected binary WebSocket frame");
}

function defaultWsFactory(url: string): WebSocketLike {
  const WS = globalThis.WebSocket as unknown as new (u: string) => WebSocketLike;
  return new WS(url);
}

function openSocketWithTimeout(url: string, timeoutMs: number, factory: WebSocketFactory): Promise<WebSocketLike> {
  return new Promise((resolve, reject) => {
    const ws = factory(url);
    ws.binaryType = "arraybuffer";
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        try {
          ws.close();
        } catch {
          // ignore
        }
        reject(new Error(`WebSocket connect timeout for ${url}`));
      }
    }, timeoutMs);
    ws.onopen = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        resolve(ws);
      }
    };
    ws.onerror = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`WebSocket error connecting to ${url}`));
      }
    };
    ws.onclose = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`WebSocket closed before open for ${url}`));
      }
    };
  });
}

export class AkmuxMobileClient {
  private ws: WebSocketLike | null = null;
  private transport: NoiseTransport | null = null;
  private activeTransportMode: TransportMode = "direct_e2ee";
  private nextRpcId = 1;
  private lastEventSeq = 0;
  private readonly pending = new Map<number, PendingRpc>();

  constructor(private readonly opts: MobileClientOptions) {}

  get transportMode(): TransportMode {
    return this.activeTransportMode;
  }

  get isConnected(): boolean {
    return this.ws !== null && this.transport !== null;
  }

  get lastSeq(): number {
    return this.lastEventSeq;
  }

  /**
   * Direct-First with Relay Fallback:
   * 1) Races all direct endpoints concurrently with bounded probe timeout.
   * 2) Seamlessly falls back to `<relayUrl>/client/<hostId>` if all direct endpoints fail.
   * 3) Completes `Noise_IK_25519_ChaChaPoly_SHA256` mutual authentication.
   */
  async connect(): Promise<NoiseServerAckPayload> {
    const factory = this.opts.wsFactory ?? defaultWsFactory;
    const probeMs = this.opts.directProbeTimeoutMs ?? 1500;

    let ws: WebSocketLike | null = null;
    if (this.opts.directEndpoints.length > 0) {
      let winnerSelected = false;
      try {
        ws = await Promise.any(
          this.opts.directEndpoints.map(async (ep) => {
            const candidate = await openSocketWithTimeout(normalizeWsUrl(ep), probeMs, factory);
            if (winnerSelected) {
              // Close losing probe sockets immediately so akmuxd never leaks handshake tasks!
              try {
                candidate.close();
              } catch {
                // ignore
              }
              throw new Error("superseded by faster direct endpoint");
            }
            winnerSelected = true;
            return candidate;
          }),
        );
        this.activeTransportMode = "direct_e2ee";
      } catch {
        ws = null;
      }
    }

    if (!ws && this.opts.relayUrl) {
      const base = this.opts.relayUrl.replace(/\/+$/, "");
      ws = await openSocketWithTimeout(`${base}/client/${this.opts.hostId}`, 5000, factory);
      this.activeTransportMode = "e2ee_relay";
    }

    if (!ws) {
      throw new Error("All direct endpoints unreachable and no relay configured");
    }

    // Perform Noise_IK handshake with guaranteed socket cleanup on any failure
    try {
      const hostPub = decodeBase64Url(this.opts.hostStaticPubkeyB64Url);
      const hello: NoiseClientHelloPayload = {
        device_id: this.opts.deviceId,
        device_name: this.opts.deviceName,
        device_platform: this.opts.devicePlatform,
        pairing_token: this.opts.pairingToken ?? null,
      };
      const { initiator, msg1 } = NoiseIkInitiator.initiate(
        this.opts.localStatic,
        hostPub,
        utf8Encode(JSON.stringify(hello)),
      );

      const msg2Promise = new Promise<Uint8Array>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("Noise handshake timed out")), 10_000);
        ws!.onmessage = (ev) => {
          clearTimeout(timer);
          try {
            resolve(toUint8Array(ev.data));
          } catch (err) {
            reject(err);
          }
        };
        ws!.onclose = () => {
          clearTimeout(timer);
          reject(new Error("Connection closed during Noise handshake"));
        };
        ws!.onerror = () => {
          clearTimeout(timer);
          reject(new Error("Transport error during Noise handshake"));
        };
      });

      ws.send(msg1);
      const msg2 = await msg2Promise;
      const { transport, payload } = initiator.complete(msg2);
      const ack = JSON.parse(utf8Decode(payload)) as NoiseServerAckPayload;
      if (!ack.accepted) {
        transport.zeroize();
        throw new Error(ack.reason ?? "Host rejected connection");
      }
      if (ack.protocol_version !== PROTOCOL_VERSION) {
        transport.zeroize();
        throw new Error(`Protocol version mismatch: remote v${ack.protocol_version}, local v${PROTOCOL_VERSION}`);
      }
      if (ack.host_id !== this.opts.hostId) {
        transport.zeroize();
        throw new Error(`Remote host_id mismatch: expected ${this.opts.hostId}, got ${ack.host_id}`);
      }

      this.ws = ws;
      this.transport = transport;
      this.attachLiveHandlers(ws);
      return ack;
    } catch (err) {
      try {
        ws.close();
      } catch {
        // ignore
      }
      throw err;
    }
  }

  private attachLiveHandlers(ws: WebSocketLike): void {
    ws.onmessage = (ev) => {
      if (!this.transport) return;
      try {
        const plain = this.transport.decrypt(toUint8Array(ev.data));
        const { frame } = decodeBridgeFrame(plain);
        if (frame.channel === 0) {
          const resp = JSON.parse(utf8Decode(frame.payload)) as {
            id: number;
            result?: unknown;
            error?: { code: string; message: string };
          };
          const waiter = this.pending.get(resp.id);
          if (waiter) {
            clearTimeout(waiter.timer);
            this.pending.delete(resp.id);
            if (resp.error) {
              waiter.reject(new Error(`${resp.error.code}: ${resp.error.message}`));
            } else {
              waiter.resolve(resp.result);
            }
          }
        } else if (frame.channel === 1) {
          const env = JSON.parse(utf8Decode(frame.payload)) as RpcEventEnvelope;
          if (env.event_seq > this.lastEventSeq) {
            this.lastEventSeq = env.event_seq;
          }
          this.opts.onEvent?.(env);
        } else if (frame.channel === 2) {
          this.opts.onBinaryFrame?.(frame.payload);
        }
      } catch {
        this.close();
      }
    };

    ws.onclose = () => this.handleDisconnect();
    ws.onerror = () => this.handleDisconnect();
  }

  private handleDisconnect(): void {
    const wasConnected = this.ws !== null;
    this.ws = null;
    this.transport?.zeroize();
    this.transport = null;
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.reject(new Error("E2EE connection closed"));
    }
    this.pending.clear();
    if (wasConnected) {
      this.opts.onDisconnect?.();
    }
  }

  async call<T = unknown>(method: string, params?: Record<string, unknown>): Promise<T> {
    if (!this.ws || !this.transport) {
      throw new Error("Client is not connected");
    }
    const id = this.nextRpcId++;
    const reqObj = params ? { method, params } : { method };
    const env = {
      protocol_version: PROTOCOL_VERSION,
      id,
      request: reqObj,
    };
    const encodedFrame = encodeBridgeFrame({
      channel: 0,
      flags: 0,
      payload: utf8Encode(JSON.stringify(env)),
    });
    const ct = this.transport.encrypt(encodedFrame);

    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`RPC ${method} timed out`));
      }, 30_000);
      this.pending.set(id, {
        resolve: (v) => resolve(v as T),
        reject,
        timer,
      });
      try {
        this.ws!.send(ct);
      } catch (err) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  }

  /** Reconnects after Wi-Fi/5G drop and replays missed events since the pre-reconnect sequence. */
  async reconnectAndCatchUp(): Promise<{ currentSeq: number; missedEvents: RpcEventEnvelope[]; snapshotRequired: boolean }> {
    // Capture sequence BEFORE connecting so live events arriving post-handshake cannot skip gaps!
    const resumeFromSeq = this.lastEventSeq;
    this.close();
    await this.connect();
    const res = await this.call<{
      type: "event_subscription";
      data: {
        current_seq: number;
        missed_events: RpcEventEnvelope[];
        snapshot_required: boolean;
      };
    }>("subscribe_events", { since_seq: resumeFromSeq });

    const data = res?.data ?? { current_seq: resumeFromSeq, missed_events: [], snapshot_required: false };
    for (const ev of data.missed_events) {
      if (ev.event_seq > this.lastEventSeq) {
        this.lastEventSeq = ev.event_seq;
      }
      this.opts.onEvent?.(ev);
    }
    if (data.current_seq > this.lastEventSeq) {
      this.lastEventSeq = data.current_seq;
    }
    return {
      currentSeq: data.current_seq,
      missedEvents: data.missed_events,
      snapshotRequired: data.snapshot_required,
    };
  }

  close(): void {
    const socket = this.ws;
    this.ws = null;
    this.transport?.zeroize();
    this.transport = null;
    if (socket) {
      try {
        socket.close();
      } catch {
        // ignore
      }
    }
    this.handleDisconnect();
  }
}
