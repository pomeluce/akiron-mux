/**
 * Spec-compliant `Noise_IK_25519_ChaChaPoly_SHA256` End-to-End Encryption for Expo Mobile.
 *
 * Uses ONLY audited `@noble/curves`, `@noble/ciphers`, and `@noble/hashes` primitives,
 * matching `crates/akmux-protocol/src/noise.rs` byte-for-byte (verified via
 * `tests/vectors/noise_ik_golden.json`).
 */

import { x25519 } from "@noble/curves/ed25519";
import { chacha20poly1305 } from "@noble/ciphers/chacha";
import { sha256 } from "@noble/hashes/sha256";
import { hmac } from "@noble/hashes/hmac";
import { E2EE_PROLOGUE } from "./generated/protocol";
import { decodeBase64Url, encodeBase64Url, utf8Encode } from "./base64url";

export const NOISE_PROTOCOL_NAME = utf8Encode("Noise_IK_25519_ChaChaPoly_SHA256");

export interface StaticKeypair {
  secret: Uint8Array;
  publicKey: Uint8Array;
}

export function generateStaticKeypair(): StaticKeypair {
  const secret = x25519.utils.randomPrivateKey();
  return staticKeypairFromSecret(secret);
}

export function staticKeypairFromSecret(secret: Uint8Array): StaticKeypair {
  if (secret.length !== 32) {
    throw new Error(`Expected 32-byte secret key, got ${secret.length}`);
  }
  const secretCopy = new Uint8Array(secret);
  const publicKey = x25519.getPublicKey(secretCopy);
  return { secret: secretCopy, publicKey };
}

export function staticKeypairFromSecretB64Url(encoded: string): StaticKeypair {
  return staticKeypairFromSecret(decodeBase64Url(encoded));
}

export function keypairPublicB64Url(kp: StaticKeypair): string {
  return encodeBase64Url(kp.publicKey);
}

export function keypairSecretB64Url(kp: StaticKeypair): string {
  return encodeBase64Url(kp.secret);
}

/** Constant-time check rejecting all-zero X25519 low-order DH outputs (RFC 7748 §6.1). */
export function assertContributoryDh(shared: Uint8Array): Uint8Array {
  let acc = 0;
  for (let i = 0; i < shared.length; i++) {
    acc |= shared[i];
  }
  if (acc === 0) {
    throw new Error("Non-contributory X25519 low-order public key rejected");
  }
  return shared;
}

function concatBytes(...chunks: Uint8Array[]): Uint8Array {
  const total = chunks.reduce((acc, c) => acc + c.length, 0);
  const out = new Uint8Array(total);
  let off = 0;
  for (const c of chunks) {
    out.set(c, off);
    off += c.length;
  }
  return out;
}

function writeU64Le(n: bigint): Uint8Array {
  const buf = new Uint8Array(8);
  let v = n;
  for (let i = 0; i < 8; i++) {
    buf[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return buf;
}

function readU64Le(bytes: Uint8Array): bigint {
  let v = 0n;
  for (let i = 7; i >= 0; i--) {
    v = (v << 8n) | BigInt(bytes[i]);
  }
  return v;
}

function noiseNonce(n: bigint): Uint8Array {
  const nonce = new Uint8Array(12);
  nonce.set(writeU64Le(n), 4);
  return nonce;
}

function noiseHkdf2(chainingKey: Uint8Array, ikm: Uint8Array): [Uint8Array, Uint8Array] {
  const tempKey = hmac(sha256, chainingKey, ikm);
  const out1 = hmac(sha256, tempKey, new Uint8Array([0x01]));
  const buf2 = new Uint8Array(33);
  buf2.set(out1, 0);
  buf2[32] = 0x02;
  const out2 = hmac(sha256, tempKey, buf2);
  tempKey.fill(0);
  buf2.fill(0);
  return [out1, out2];
}

class SymmetricState {
  h: Uint8Array;
  ck: Uint8Array;
  k: Uint8Array | null = null;
  n: bigint = 0n;

  constructor(prologue: Uint8Array, responderStaticPub: Uint8Array) {
    this.h = new Uint8Array(NOISE_PROTOCOL_NAME);
    this.ck = new Uint8Array(NOISE_PROTOCOL_NAME);
    this.mixHash(prologue);
    this.mixHash(responderStaticPub);
  }

  mixHash(data: Uint8Array): void {
    this.h = sha256(concatBytes(this.h, data));
  }

  mixKey(ikm: Uint8Array): void {
    const [ck, tempK] = noiseHkdf2(this.ck, ikm);
    this.ck = ck;
    this.k = tempK;
    this.n = 0n;
  }

  encryptAndHash(plaintext: Uint8Array): Uint8Array {
    let out: Uint8Array;
    if (this.k) {
      const cipher = chacha20poly1305(this.k, noiseNonce(this.n), this.h);
      out = cipher.encrypt(plaintext);
      this.n += 1n;
    } else {
      out = new Uint8Array(plaintext);
    }
    this.mixHash(out);
    return out;
  }

  decryptAndHash(ciphertext: Uint8Array): Uint8Array {
    let out: Uint8Array;
    if (this.k) {
      const cipher = chacha20poly1305(this.k, noiseNonce(this.n), this.h);
      out = cipher.decrypt(ciphertext);
      this.n += 1n;
    } else {
      out = new Uint8Array(ciphertext);
    }
    this.mixHash(ciphertext);
    return out;
  }

  split(): [CipherState, CipherState] {
    const [k1, k2] = noiseHkdf2(this.ck, new Uint8Array(0));
    this.zeroize();
    return [new CipherState(k1), new CipherState(k2)];
  }

  zeroize(): void {
    this.ck.fill(0);
    if (this.k) {
      this.k.fill(0);
      this.k = null;
    }
  }
}

export class CipherState {
  private readonly key: Uint8Array;
  private nextNonce: bigint = 0n;

  constructor(key: Uint8Array) {
    this.key = new Uint8Array(key);
  }

  zeroize(): void {
    this.key.fill(0);
  }

  encryptFrame(plaintext: Uint8Array): Uint8Array {
    const nonce = this.nextNonce;
    this.nextNonce += 1n;
    const cipher = chacha20poly1305(this.key, noiseNonce(nonce));
    const ct = cipher.encrypt(plaintext);
    return concatBytes(writeU64Le(nonce), ct);
  }

  decryptFrame(frame: Uint8Array): Uint8Array {
    if (frame.length < 8 + 16) {
      throw new Error("Truncated Noise transport frame");
    }
    const received = readU64Le(frame.subarray(0, 8));
    if (received !== this.nextNonce) {
      throw new Error(`Noise replay or nonce mismatch (expected ${this.nextNonce}, got ${received})`);
    }
    const cipher = chacha20poly1305(this.key, noiseNonce(received));
    const pt = cipher.decrypt(frame.subarray(8));
    this.nextNonce += 1n;
    return pt;
  }
}

export class NoiseTransport {
  constructor(
    private readonly sendCipher: CipherState,
    private readonly recvCipher: CipherState,
    public readonly remoteStaticPub: Uint8Array,
    public readonly handshakeHash: Uint8Array,
  ) {}

  encrypt(plaintext: Uint8Array): Uint8Array {
    return this.sendCipher.encryptFrame(plaintext);
  }

  decrypt(ciphertext: Uint8Array): Uint8Array {
    return this.recvCipher.decryptFrame(ciphertext);
  }

  zeroize(): void {
    this.sendCipher.zeroize();
    this.recvCipher.zeroize();
  }
}

export class NoiseIkInitiator {
  private constructor(
    private readonly state: SymmetricState,
    private readonly localStatic: StaticKeypair,
    private readonly localEphemeral: StaticKeypair,
    private readonly remoteStaticPub: Uint8Array,
  ) {}

  static initiate(
    localStatic: StaticKeypair,
    remoteStaticPub: Uint8Array,
    payload: Uint8Array,
    ephemeralOverride?: StaticKeypair,
  ): { initiator: NoiseIkInitiator; msg1: Uint8Array } {
    const localEphemeral = ephemeralOverride ?? generateStaticKeypair();
    const state = new SymmetricState(utf8Encode(E2EE_PROLOGUE), remoteStaticPub);

    // -> e
    state.mixHash(localEphemeral.publicKey);
    // -> es
    const es = assertContributoryDh(x25519.getSharedSecret(localEphemeral.secret, remoteStaticPub));
    state.mixKey(es);
    es.fill(0);
    // -> s
    const encS = state.encryptAndHash(localStatic.publicKey);
    // -> ss
    const ss = assertContributoryDh(x25519.getSharedSecret(localStatic.secret, remoteStaticPub));
    state.mixKey(ss);
    ss.fill(0);
    // -> payload
    const encPayload = state.encryptAndHash(payload);

    const msg1 = concatBytes(localEphemeral.publicKey, encS, encPayload);
    return {
      initiator: new NoiseIkInitiator(state, localStatic, localEphemeral, remoteStaticPub),
      msg1,
    };
  }

  complete(msg2: Uint8Array): { transport: NoiseTransport; payload: Uint8Array } {
    if (msg2.length < 32 + 16) {
      throw new Error("Truncated Noise msg2");
    }
    const rePub = msg2.subarray(0, 32);
    this.state.mixHash(rePub);

    // <- ee
    const ee = assertContributoryDh(x25519.getSharedSecret(this.localEphemeral.secret, rePub));
    this.state.mixKey(ee);
    ee.fill(0);

    // <- se
    const se = assertContributoryDh(x25519.getSharedSecret(this.localStatic.secret, rePub));
    this.state.mixKey(se);
    se.fill(0);

    // <- payload
    const payload = this.state.decryptAndHash(msg2.subarray(32));
    const handshakeHash = new Uint8Array(this.state.h);
    const [send, recv] = this.state.split();

    return {
      transport: new NoiseTransport(send, recv, this.remoteStaticPub, handshakeHash),
      payload,
    };
  }
}

/** Responder helper used for symmetric end-to-end transport testing in Jest. */
export class NoiseIkResponder {
  private constructor(
    private readonly state: SymmetricState,
    private readonly remoteEphemeralPub: Uint8Array,
    public readonly remoteStaticPub: Uint8Array,
  ) {}

  static readMessage1(localStatic: StaticKeypair, msg1: Uint8Array): { responder: NoiseIkResponder; payload: Uint8Array } {
    if (msg1.length < 96) throw new Error("Truncated Noise msg1");
    const state = new SymmetricState(utf8Encode(E2EE_PROLOGUE), localStatic.publicKey);
    const iePub = msg1.subarray(0, 32);
    state.mixHash(iePub);
    const es = assertContributoryDh(x25519.getSharedSecret(localStatic.secret, iePub));
    state.mixKey(es);
    es.fill(0);
    const remoteStaticPub = state.decryptAndHash(msg1.subarray(32, 80));
    const ss = assertContributoryDh(x25519.getSharedSecret(localStatic.secret, remoteStaticPub));
    state.mixKey(ss);
    ss.fill(0);
    const payload = state.decryptAndHash(msg1.subarray(80));
    return { responder: new NoiseIkResponder(state, iePub, remoteStaticPub), payload };
  }

  writeMessage2(payload: Uint8Array): { transport: NoiseTransport; msg2: Uint8Array } {
    const localEphem = generateStaticKeypair();
    this.state.mixHash(localEphem.publicKey);
    const ee = assertContributoryDh(x25519.getSharedSecret(localEphem.secret, this.remoteEphemeralPub));
    this.state.mixKey(ee);
    ee.fill(0);
    const se = assertContributoryDh(x25519.getSharedSecret(localEphem.secret, this.remoteStaticPub));
    this.state.mixKey(se);
    se.fill(0);
    const encPayload = this.state.encryptAndHash(payload);
    const handshakeHash = new Uint8Array(this.state.h);
    const [recv, send] = this.state.split();
    return {
      transport: new NoiseTransport(send, recv, this.remoteStaticPub, handshakeHash),
      msg2: concatBytes(localEphem.publicKey, encPayload),
    };
  }
}
