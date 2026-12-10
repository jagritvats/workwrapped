// @ts-check
// Validation of the optional client-rendered OG image. Anything off -> null (image ignored).

import { MAX_PNG_BYTES, OG_HEIGHT, OG_WIDTH } from "./config.js";

const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
// Chunks kept when re-emitting the PNG. Text/EXIF/time and unknown chunks are dropped so a
// stray metadata chunk can never leak anything.
const KEEP = new Set(["IHDR", "PLTE", "IDAT", "IEND", "tRNS", "gAMA", "cHRM", "sRGB", "iCCP", "pHYs", "sBIT"]);

/**
 * Decodes `data:image/png;base64,...`, checks the signature, IHDR 1200x630, chunk structure
 * and size, and returns a metadata-stripped copy. Returns null when unusable.
 * @param {string | null | undefined} dataUrl
 * @returns {Uint8Array | null}
 */
export function decodeOgPng(dataUrl) {
  if (typeof dataUrl !== "string") return null;
  const prefix = "data:image/png;base64,";
  if (!dataUrl.startsWith(prefix)) return null;
  const b64 = dataUrl.slice(prefix.length);
  // Quick size gate before decoding (base64 is 4/3 of bytes).
  if (b64.length > Math.ceil((MAX_PNG_BYTES * 4) / 3) + 4) return null;
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(b64)) return null;
  let bin;
  try {
    bin = atob(b64);
  } catch {
    return null;
  }
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return sanitizePng(bytes);
}

/**
 * @param {Uint8Array} bytes
 * @returns {Uint8Array | null}
 */
export function sanitizePng(bytes) {
  if (bytes.length > MAX_PNG_BYTES || bytes.length < 8 + 25 + 12) return null;
  for (let i = 0; i < 8; i++) if (bytes[i] !== SIGNATURE[i]) return null;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);

  // First chunk must be IHDR with the exact OG dimensions.
  if (dv.getUint32(8) !== 13 || chunkType(bytes, 12) !== "IHDR") return null;
  if (dv.getUint32(16) !== OG_WIDTH || dv.getUint32(20) !== OG_HEIGHT) return null;

  /** @type {Uint8Array[]} */
  const kept = [bytes.subarray(0, 8)];
  let off = 8;
  let sawIdat = false;
  let sawEnd = false;
  while (off + 12 <= bytes.length) {
    const len = dv.getUint32(off);
    const type = chunkType(bytes, off + 4);
    if (!/^[A-Za-z]{4}$/.test(type)) return null;
    const end = off + 12 + len;
    if (end > bytes.length) return null;
    if (type === "IDAT") sawIdat = true;
    if (KEEP.has(type)) kept.push(bytes.subarray(off, end));
    off = end;
    if (type === "IEND") {
      sawEnd = true;
      break;
    }
  }
  if (!sawIdat || !sawEnd) return null;

  const total = kept.reduce((n, k) => n + k.length, 0);
  const out = new Uint8Array(total);
  let p = 0;
  for (const k of kept) {
    out.set(k, p);
    p += k.length;
  }
  return out;
}

/** @param {Uint8Array} b @param {number} at */
function chunkType(b, at) {
  return String.fromCharCode(b[at], b[at + 1], b[at + 2], b[at + 3]);
}
