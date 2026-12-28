/**
 * 3-Channel Binary Bridge Framing matching `crates/akmux-protocol/src/framing.rs`.
 * Wire header: [channel: u8][flags: u8][reserved: u16][payload_len: u32 big-endian]
 */

import { FrameChannel, MAX_FRAME_LEN } from "./generated/protocol";

export interface BridgeFrame {
  channel: FrameChannel;
  flags: number;
  payload: Uint8Array;
}

export function encodeBridgeFrame(frame: BridgeFrame): Uint8Array {
  if (frame.payload.length > MAX_FRAME_LEN) {
    throw new Error(`Frame payload too large: ${frame.payload.length} > ${MAX_FRAME_LEN}`);
  }
  const out = new Uint8Array(8 + frame.payload.length);
  const view = new DataView(out.buffer, out.byteOffset, out.byteLength);
  out[0] = frame.channel;
  out[1] = frame.flags & 0xff;
  out[2] = 0;
  out[3] = 0;
  view.setUint32(4, frame.payload.length, false);
  out.set(frame.payload, 8);
  return out;
}

export function decodeBridgeFrame(bytes: Uint8Array): { frame: BridgeFrame; consumed: number } {
  if (bytes.length < 8) {
    throw new Error("Truncated BridgeFrame header");
  }
  const rawChannel = bytes[0];
  if (rawChannel !== 0 && rawChannel !== 1 && rawChannel !== 2) {
    throw new Error(`Invalid BridgeFrame channel: ${rawChannel}`);
  }
  const flags = bytes[1];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const payloadLen = view.getUint32(4, false);
  if (payloadLen > MAX_FRAME_LEN) {
    throw new Error(`BridgeFrame too large: ${payloadLen}`);
  }
  if (bytes.length < 8 + payloadLen) {
    throw new Error("Truncated BridgeFrame payload");
  }
  return {
    frame: {
      channel: rawChannel as FrameChannel,
      flags,
      payload: bytes.slice(8, 8 + payloadLen),
    },
    consumed: 8 + payloadLen,
  };
}
