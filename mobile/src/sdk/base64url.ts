// Pure RFC 4648 URL-safe Base64 without padding (Hermes / React Native & Node compatible).

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const LOOKUP = new Int16Array(128).fill(-1);
for (let i = 0; i < ALPHABET.length; i++) {
  LOOKUP[ALPHABET.charCodeAt(i)] = i;
}

export function encodeBase64Url(bytes: Uint8Array): string {
  let out = "";
  let i = 0;
  for (; i + 2 < bytes.length; i += 3) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
    out += ALPHABET[(n >>> 18) & 63];
    out += ALPHABET[(n >>> 12) & 63];
    out += ALPHABET[(n >>> 6) & 63];
    out += ALPHABET[n & 63];
  }
  const rem = bytes.length - i;
  if (rem === 1) {
    const n = bytes[i] << 16;
    out += ALPHABET[(n >>> 18) & 63];
    out += ALPHABET[(n >>> 12) & 63];
  } else if (rem === 2) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8);
    out += ALPHABET[(n >>> 18) & 63];
    out += ALPHABET[(n >>> 12) & 63];
    out += ALPHABET[(n >>> 6) & 63];
  }
  return out;
}

export function decodeBase64Url(input: string): Uint8Array {
  const s = input.trim().replace(/=+$/, "");
  if (s.length % 4 === 1) {
    throw new Error("Invalid base64url length");
  }
  const outLen = Math.floor((s.length * 3) / 4);
  const out = new Uint8Array(outLen);
  let o = 0;
  for (let i = 0; i < s.length; i += 4) {
    const c0 = charVal(s, i);
    const c1 = charVal(s, i + 1);
    const c2 = i + 2 < s.length ? charVal(s, i + 2) : 0;
    const c3 = i + 3 < s.length ? charVal(s, i + 3) : 0;
    const n = (c0 << 18) | (c1 << 12) | (c2 << 6) | c3;
    if (o < outLen) out[o++] = (n >>> 16) & 0xff;
    if (o < outLen) out[o++] = (n >>> 8) & 0xff;
    if (o < outLen) out[o++] = n & 0xff;
  }
  return out;
}

function charVal(s: string, idx: number): number {
  const code = s.charCodeAt(idx);
  const val = code < 128 ? LOOKUP[code] : -1;
  if (val < 0) {
    throw new Error(`Invalid base64url character at index ${idx}`);
  }
  return val;
}

export function utf8Encode(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}

export function utf8Decode(bytes: Uint8Array): string {
  return new TextDecoder().decode(bytes);
}
