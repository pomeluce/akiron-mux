/**
 * Zero-Plaintext Encrypted Mobile Push Decryption & Derivation (`PLAN.md` Step 3.6).
 *
 * Byte-for-byte compatible with `crates/akmux-protocol/src/push.rs`
 * (verified via `tests/vectors/push_crypto_golden.json`).
 */

import { x25519 } from "@noble/curves/ed25519";
import { chacha20poly1305 } from "@noble/ciphers/chacha";
import { hkdf } from "@noble/hashes/hkdf";
import { sha256 } from "@noble/hashes/sha256";
import { OpaquePushEnvelope, PushNotificationPayload } from "./generated/protocol";
import { decodeBase64Url, encodeBase64Url, utf8Decode, utf8Encode } from "./base64url";
import { assertContributoryDh, StaticKeypair } from "./noise";

export const PUSH_HKDF_SALT = utf8Encode("akmux-push/v1");
export const PUSH_AAD = utf8Encode("akmux-push-envelope/1");

export function derivePushEncryptionKey(
  localStatic: StaticKeypair,
  peerStaticPub: Uint8Array,
  deviceId: string,
): Uint8Array {
  const shared = assertContributoryDh(x25519.getSharedSecret(localStatic.secret, peerStaticPub));
  try {
    return hkdf(sha256, shared, PUSH_HKDF_SALT, utf8Encode(deviceId), 32);
  } finally {
    shared.fill(0);
  }
}

export function encryptPushPayloadWithNonce(
  pushKey: Uint8Array,
  nonce: Uint8Array,
  devicePushToken: string,
  payload: PushNotificationPayload,
): OpaquePushEnvelope {
  if (nonce.length !== 12) {
    throw new Error("Push AEAD nonce must be 12 bytes");
  }
  const plaintext = utf8Encode(JSON.stringify(payload));
  const cipher = chacha20poly1305(pushKey, nonce, PUSH_AAD);
  const ct = cipher.encrypt(plaintext);
  const blob = new Uint8Array(12 + ct.length);
  blob.set(nonce, 0);
  blob.set(ct, 12);
  return {
    device_push_token: devicePushToken,
    ciphertext_blob: encodeBase64Url(blob),
  };
}

export function decryptPushPayload(pushKey: Uint8Array, ciphertextBlob: string): PushNotificationPayload {
  const raw = decodeBase64Url(ciphertextBlob);
  if (raw.length < 12 + 16) {
    throw new Error("Truncated push ciphertext blob");
  }
  const nonce = raw.subarray(0, 12);
  const ct = raw.subarray(12);
  const cipher = chacha20poly1305(pushKey, nonce, PUSH_AAD);
  const plain = cipher.decrypt(ct);
  return JSON.parse(utf8Decode(plain)) as PushNotificationPayload;
}
