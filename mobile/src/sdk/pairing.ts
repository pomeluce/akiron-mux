/**
 * Pairing Offer URI parser (`akmux://pair#offer=<base64url>`) and hardware-backed
 * `expo-secure-store` key persistence seam (private keys NEVER touch AsyncStorage).
 */

import { PairingOffer, PROTOCOL_VERSION } from "./generated/protocol";
import { decodeBase64Url, encodeBase64Url, utf8Decode } from "./base64url";
import {
  generateStaticKeypair,
  keypairPublicB64Url,
  keypairSecretB64Url,
  StaticKeypair,
  staticKeypairFromSecretB64Url,
} from "./noise";
import { derivePushEncryptionKey } from "./push";

export interface SecureKeyStorage {
  getItem(key: string): Promise<string | null>;
  setItem(key: string, value: string): Promise<void>;
  deleteItem(key: string): Promise<void>;
}

/** Deterministic in-memory storage adapter for Jest unit tests. */
export class InMemoryKeyStorage implements SecureKeyStorage {
  private readonly map = new Map<string, string>();
  async getItem(key: string): Promise<string | null> {
    return this.map.get(key) ?? null;
  }
  async setItem(key: string, value: string): Promise<void> {
    this.map.set(key, value);
  }
  async deleteItem(key: string): Promise<void> {
    this.map.delete(key);
  }
}

/** Hardware-backed Expo SecureStore adapter (iOS Keychain / Android Keystore). */
export function createExpoSecureKeyStorage(): SecureKeyStorage {
  // Dynamic require keeps Node/Jest tests clean without mocking native RN modules.
  // eslint-disable-next-line @typescript-eslint/no-var-requires
  const SecureStore = require("expo-secure-store") as {
    getItemAsync: (k: string) => Promise<string | null>;
    setItemAsync: (k: string, v: string) => Promise<void>;
    deleteItemAsync: (k: string) => Promise<void>;
  };
  return {
    getItem: (k) => SecureStore.getItemAsync(k),
    setItem: (k, v) => SecureStore.setItemAsync(k, v),
    deleteItem: (k) => SecureStore.deleteItemAsync(k),
  };
}

export interface PairedHostRecord {
  hostId: string;
  displayName: string;
  hostStaticPubkeyB64Url: string;
  directEndpoints: string[];
  relayUrl?: string | null;
  pushEncKeyB64Url: string;
  pairedAt: string;
}

export interface DeviceIdentity {
  deviceId: string;
  keypair: StaticKeypair;
  publicKeyB64Url: string;
}

const DEVICE_ID_KEY = "akmux.device.id";
const DEVICE_SECRET_KEY = "akmux.device.static_secret";
const PAIRED_HOSTS_KEY = "akmux.paired.hosts";

/**
 * Strictly validates an `akmux://pair#offer=<base64url>` URI.
 * Enforces fragment-only encoding (never `?offer=` query params) and expiration check.
 */
export function parsePairingOfferUri(uri: string, nowMs: number = Date.now()): PairingOffer {
  const trimmed = uri.trim();
  const prefix = "akmux://pair#offer=";
  if (!trimmed.startsWith(prefix)) {
    throw new Error("Invalid pairing URI: must start with akmux://pair#offer= (fragment-only)");
  }
  const encoded = trimmed.slice(prefix.length);
  if (!encoded || encoded.includes("?") || encoded.includes("&")) {
    throw new Error("Invalid pairing URI payload");
  }
  const decoded = JSON.parse(utf8Decode(decodeBase64Url(encoded))) as PairingOffer;
  if (decoded.protocol_version !== PROTOCOL_VERSION) {
    throw new Error(`Unsupported protocol version ${decoded.protocol_version} (expected ${PROTOCOL_VERSION})`);
  }
  if (!decoded.host_id || !decoded.host_static_pubkey || !decoded.pairing_token) {
    throw new Error("Pairing offer missing required fields");
  }
  const pubBytes = decodeBase64Url(decoded.host_static_pubkey);
  if (pubBytes.length !== 32) {
    throw new Error("Invalid host_static_pubkey length");
  }
  const expiresMs = Date.parse(decoded.expires_at);
  if (Number.isNaN(expiresMs)) {
    throw new Error("Invalid expires_at timestamp");
  }
  if (nowMs > expiresMs) {
    throw new Error("Pairing offer expired; refresh the QR code on desktop");
  }
  return decoded;
}

export async function getOrCreateDeviceIdentity(storage: SecureKeyStorage): Promise<DeviceIdentity> {
  let deviceId = await storage.getItem(DEVICE_ID_KEY);
  let secretB64 = await storage.getItem(DEVICE_SECRET_KEY);

  let keypair: StaticKeypair;
  if (deviceId && secretB64) {
    keypair = staticKeypairFromSecretB64Url(secretB64);
  } else {
    keypair = generateStaticKeypair();
    const randSuffix = encodeBase64Url(keypair.publicKey.subarray(0, 8));
    deviceId = `mobile-${randSuffix}`;
    await storage.setItem(DEVICE_ID_KEY, deviceId);
    await storage.setItem(DEVICE_SECRET_KEY, keypairSecretB64Url(keypair));
  }

  return {
    deviceId,
    keypair,
    publicKeyB64Url: keypairPublicB64Url(keypair),
  };
}

export async function persistPairedHost(
  storage: SecureKeyStorage,
  identity: DeviceIdentity,
  offer: PairingOffer,
): Promise<PairedHostRecord> {
  const hostPubBytes = decodeBase64Url(offer.host_static_pubkey);
  const pushKey = derivePushEncryptionKey(identity.keypair, hostPubBytes, identity.deviceId);
  const record: PairedHostRecord = {
    hostId: offer.host_id,
    displayName: offer.host_display_name,
    hostStaticPubkeyB64Url: offer.host_static_pubkey,
    directEndpoints: offer.direct_endpoints,
    relayUrl: offer.relay_url ?? null,
    pushEncKeyB64Url: encodeBase64Url(pushKey),
    pairedAt: new Date().toISOString(),
  };
  const existing = await loadPairedHosts(storage);
  const filtered = existing.filter((h) => h.hostId !== record.hostId);
  filtered.unshift(record);
  await storage.setItem(PAIRED_HOSTS_KEY, JSON.stringify(filtered));
  return record;
}

export async function loadPairedHosts(storage: SecureKeyStorage): Promise<PairedHostRecord[]> {
  const raw = await storage.getItem(PAIRED_HOSTS_KEY);
  if (!raw) return [];
  try {
    return JSON.parse(raw) as PairedHostRecord[];
  } catch {
    return [];
  }
}

export async function removePairedHost(storage: SecureKeyStorage, hostId: string): Promise<void> {
  const existing = await loadPairedHosts(storage);
  const next = existing.filter((h) => h.hostId !== hostId);
  await storage.setItem(PAIRED_HOSTS_KEY, JSON.stringify(next));
}
