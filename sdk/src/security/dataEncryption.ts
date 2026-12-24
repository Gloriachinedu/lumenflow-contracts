// DATA: PII - see docs/data-classification.md
/**
 * Encrypt sensitive merchant data at rest with managed keys (issue #893).
 *
 * Authenticated envelope encryption for individual sensitive fields (bank
 * details, tax id, API secrets) before they are persisted. Keys are supplied
 * by the caller's key-management layer as a keyring keyed by `keyId`, so key
 * rotation is a matter of adding a new active key while retaining old keys for
 * decryption only.
 *
 * Ciphertext is a self-describing string:
 *   `v1.<keyId>.<iv-b64url>.<tag-b64url>.<ciphertext-b64url>`
 *
 * AES-256-GCM provides confidentiality and integrity; `keyId` is bound into the
 * additional authenticated data so an envelope cannot be replayed under a
 * different key entry.
 */

import {
  createCipheriv,
  createDecipheriv,
  createPublicKey,
  diffieHellman,
  generateKeyPairSync,
  randomBytes,
  type KeyObject,
} from "crypto";

const SCHEME = "v1";
const IV_BYTES = 12;
const KEY_BYTES = 32;

export interface ManagedKey {
  keyId: string;
  /** 32-byte AES-256 key. */
  key: Buffer | Uint8Array;
  /** When false the key may decrypt but not encrypt (rotated-out). Default: true. */
  active?: boolean;
}

export interface Keyring {
  /** Key used for new encryptions. */
  primary: ManagedKey;
  /** Older keys retained for decryption only. */
  previous?: ManagedKey[];
}

function normalizeKey(k: ManagedKey): Buffer {
  const buf = Buffer.from(k.key);
  if (buf.length !== KEY_BYTES) {
    throw new Error(`key "${k.keyId}" must be ${KEY_BYTES} bytes (AES-256)`);
  }
  return buf;
}

/**
 * Encrypt `plaintext` with the keyring's primary key.
 *
 * @throws if the primary key is inactive or the wrong length.
 */
export function encryptField(plaintext: string, keyring: Keyring): string {
  const mk = keyring.primary;
  if (mk.active === false) {
    throw new Error(`primary key "${mk.keyId}" is not active for encryption`);
  }
  const key = normalizeKey(mk);
  const iv = randomBytes(IV_BYTES);
  const cipher = createCipheriv("aes-256-gcm", key, iv);
  cipher.setAAD(Buffer.from(`${SCHEME}.${mk.keyId}`));
  const ct = Buffer.concat([
    cipher.update(Buffer.from(String(plaintext), "utf8")),
    cipher.final(),
  ]);
  const tag = cipher.getAuthTag();
  return [
    SCHEME,
    mk.keyId,
    iv.toString("base64url"),
    tag.toString("base64url"),
    ct.toString("base64url"),
  ].join(".");
}

/**
 * Decrypt an envelope produced by {@link encryptField}, selecting the key by
 * its embedded `keyId`.
 *
 * @throws if the envelope is malformed, the key is unknown, or authentication
 *         fails (tampering / wrong key).
 */
export function decryptField(envelope: string, keyring: Keyring): string {
  const parts = String(envelope).split(".");
  if (parts.length !== 5 || parts[0] !== SCHEME) {
    throw new Error("malformed ciphertext envelope");
  }
  const [, keyId, ivRaw, tagRaw, ctRaw] = parts;

  const candidates = [keyring.primary, ...(keyring.previous ?? [])];
  const mk = candidates.find((k) => k.keyId === keyId);
  if (!mk) throw new Error(`no key in keyring for keyId "${keyId}"`);

  const decipher = createDecipheriv(
    "aes-256-gcm",
    normalizeKey(mk),
    Buffer.from(ivRaw, "base64url")
  );
  decipher.setAAD(Buffer.from(`${SCHEME}.${keyId}`));
  decipher.setAuthTag(Buffer.from(tagRaw, "base64url"));
  try {
    return Buffer.concat([
      decipher.update(Buffer.from(ctRaw, "base64url")),
      decipher.final(),
    ]).toString("utf8");
  } catch {
    throw new Error("ciphertext authentication failed (tampered or wrong key)");
  }
}

/** True when `value` is an envelope this module can decrypt. */
export function isEncryptedEnvelope(value: unknown): boolean {
  return typeof value === "string" && value.startsWith(`${SCHEME}.`) &&
    value.split(".").length === 5;
}

/** Re-encrypt an envelope under the keyring's current primary key. */
export function rotateEnvelope(envelope: string, keyring: Keyring): string {
  return encryptField(decryptField(envelope, keyring), keyring);
}

/* -------------------------------------------------------------------------- */
/* Merchant-key (asymmetric) encryption for off-chain webhook payloads        */
/* -------------------------------------------------------------------------- */

const MERCHANT_SCHEME = "m1";
const X25519_PUBLIC_KEY_BYTES = 32;
const X25519_PRIVATE_KEY_BYTES = 32;

export interface MerchantKeyPair {
  /** Base64url-encoded raw 32-byte X25519 public key. */
  publicKey: string;
  /** Base64url-encoded raw 32-byte X25519 private key. */
  privateKey: string;
}

/**
 * Generate a fresh X25519 key pair for a merchant. The public key may be
 * published so webhook senders can encrypt PII fields; the private key must be
 * kept secret by the merchant.
 */
export function generateMerchantKeyPair(): MerchantKeyPair {
  const { publicKey, privateKey } = generateKeyPairSync("x25519");
  const pubDer = publicKey.export({ format: "der", type: "spki" });
  const privDer = privateKey.export({ format: "der", type: "pkcs8" });
  // Raw key material is the trailing 32 bytes of the DER encodings.
  return {
    publicKey: pubDer.subarray(pubDer.length - X25519_PUBLIC_KEY_BYTES).toString("base64url"),
    privateKey: privDer.subarray(privDer.length - X25519_PRIVATE_KEY_BYTES).toString("base64url"),
  };
}

function decodeRawKey(raw: string, expectedBytes: number, label: string): Buffer {
  if (typeof raw !== "string" || raw.length === 0) {
    throw new Error(`${label} must be a non-empty base64url string`);
  }
  const buf = Buffer.from(raw, "base64url");
  if (buf.length !== expectedBytes) {
    throw new Error(`${label} must decode to ${expectedBytes} bytes`);
  }
  return buf;
}

function importX25519PublicKey(raw: string): KeyObject {
  const bytes = decodeRawKey(raw, X25519_PUBLIC_KEY_BYTES, "merchant public key");
  // SPKI prefix for X25519: 30 2a 30 05 06 03 2b 65 6e 03 21 00
  const prefix = Buffer.from("302a300506032b656e032100", "hex");
  return createPublicKey({
    key: Buffer.concat([prefix, bytes]),
    format: "der",
    type: "spki",
  });
}

function importX25519PrivateKey(raw: string): KeyObject {
  const bytes = decodeRawKey(raw, X25519_PRIVATE_KEY_BYTES, "merchant private key");
  // PKCS#8 prefix for X25519: 30 2e 02 01 00 30 05 06 03 2b 65 6e 04 22 04 20
  const prefix = Buffer.from("302e020100300506032b656e04220420", "hex");
  return createPublicKey({
    key: Buffer.concat([prefix, bytes]),
    format: "der",
    type: "pkcs8",
  });
}

/**
 * Derive a 32-byte AES-256 key from an ephemeral X25519 key pair and the
 * recipient's public key (sealed-box style: ephemeral ECDH + HKDF-like
 * expansion via SHA-256 of the shared secret and both public keys).
 */
function deriveMerchantSharedKey(
  sharedSecret: Buffer,
  ephemeralPublic: Buffer,
  recipientPublic: Buffer
): Buffer {
  // Bind both public keys into the KDF input to prevent key substitution.
  const { createHash } = require("crypto") as typeof import("crypto");
  return createHash("sha256")
    .update(sharedSecret)
    .update(ephemeralPublic)
    .update(recipientPublic)
    .digest();
}

/**
 * Encrypt `plaintext` so that only the holder of the matching merchant private
 * key can decrypt it.
 *
 * Envelope format:
 *   `m1.<ephemeralPublicKey-b64url>.<iv-b64url>.<tag-b64url>.<ciphertext-b64url>`
 *
 * @throws if the merchant public key is malformed.
 */
export function encryptForMerchant(plaintext: string, merchantPublicKey: string): string {
  const recipientPublic = importX25519PublicKey(merchantPublicKey);
  const recipientRaw = decodeRawKey(
    merchantPublicKey,
    X25519_PUBLIC_KEY_BYTES,
    "merchant public key"
  );

  const ephemeral = generateKeyPairSync("x25519");
  const ephemeralPublicDer = ephemeral.publicKey.export({ format: "der", type: "spki" });
  const ephemeralRaw = ephemeralPublicDer.subarray(
    ephemeralPublicDer.length - X25519_PUBLIC_KEY_BYTES
  );

  const sharedSecret = diffieHellman({
    privateKey: ephemeral.privateKey,
    publicKey: recipientPublic,
  });
  const key = deriveMerchantSharedKey(sharedSecret, ephemeralRaw, recipientRaw);

  const iv = randomBytes(IV_BYTES);
  const cipher = createCipheriv("aes-256-gcm", key, iv);
  cipher.setAAD(Buffer.from(`${MERCHANT_SCHEME}.${ephemeralRaw.toString("base64url")}`));
  const ct = Buffer.concat([
    cipher.update(Buffer.from(String(plaintext), "utf8")),
    cipher.final(),
  ]);
  const tag = cipher.getAuthTag();

  return [
    MERCHANT_SCHEME,
    ephemeralRaw.toString("base64url"),
    iv.toString("base64url"),
    tag.toString("base64url"),
    ct.toString("base64url"),
  ].join(".");
}

/**
 * Decrypt an envelope produced by {@link encryptForMerchant} using the
 * merchant's private key.
 *
 * @throws if the envelope is malformed, the key is invalid, or authentication
 *         fails (tampering / wrong key).
 */
export function decryptForMerchant(envelope: string, merchantPrivateKey: string): string {
  const parts = String(envelope).split(".");
  if (parts.length !== 5 || parts[0] !== MERCHANT_SCHEME) {
    throw new Error("malformed merchant ciphertext envelope");
  }
  const [, ephemeralRawB64, ivRaw, tagRaw, ctRaw] = parts;

  const privateKey = importX25519PrivateKey(merchantPrivateKey);
  const privateRaw = decodeRawKey(
    merchantPrivateKey,
    X25519_PRIVATE_KEY_BYTES,
    "merchant private key"
  );
  const ephemeralRaw = decodeRawKey(
    ephemeralRawB64,
    X25519_PUBLIC_KEY_BYTES,
    "ephemeral public key"
  );

  // Reconstruct the ephemeral public key from its raw bytes.
  const prefix = Buffer.from("302a300506032b656e032100", "hex");
  const ephemeralPublic = createPublicKey({
    key: Buffer.concat([prefix, ephemeralRaw]),
    format: "der",
    type: "spki",
  });

  // Reconstruct the merchant public key from the private key for KDF binding.
  const merchantPublicDer = createPublicKey(privateKey).export({ format: "der", type: "spki" });
  const merchantPublicRaw = merchantPublicDer.subarray(
    merchantPublicDer.length - X25519_PUBLIC_KEY_BYTES
  );

  const sharedSecret = diffieHellman({
    privateKey,
    publicKey: ephemeralPublic,
  });
  const key = deriveMerchantSharedKey(sharedSecret, ephemeralRaw, merchantPublicRaw);

  const decipher = createDecipheriv("aes-256-gcm", key, Buffer.from(ivRaw, "base64url"));
  decipher.setAAD(Buffer.from(`${MERCHANT_SCHEME}.${ephemeralRawB64}`));
  decipher.setAuthTag(Buffer.from(tagRaw, "base64url"));
  try {
    return Buffer.concat([
      decipher.update(Buffer.from(ctRaw, "base64url")),
      decipher.final(),
    ]).toString("utf8");
  } catch {
    throw new Error("merchant ciphertext authentication failed (tampered or wrong key)");
  }
}

/** True when `value` is an envelope produced by {@link encryptForMerchant}. */
export function isMerchantEnvelope(value: unknown): boolean {
  return (
    typeof value === "string" &&
    value.startsWith(`${MERCHANT_SCHEME}.`) &&
    value.split(".").length === 5
  );
}

/**
 * Encrypt the listed PII fields of an object with the merchant public key.
 * Non-listed fields are copied through unchanged. Fields that are `undefined`
 * or `null` are left as-is.
 */
export function encryptPiiFields<T extends Record<string, unknown>>(
  payload: T,
  fields: readonly string[],
  merchantPublicKey: string
): Record<string, unknown> {
  const out: Record<string, unknown> = { ...payload };
  for (const field of fields) {
    const value = out[field];
    if (value === undefined || value === null) continue;
    out[field] = encryptForMerchant(
      typeof value === "string" ? value : JSON.stringify(value),
      merchantPublicKey
    );
  }
  return out;
}

/**
 * Decrypt the listed PII fields of an object with the merchant private key.
 * Fields that are not merchant envelopes are copied through unchanged.
 */
export function decryptPiiFields<T extends Record<string, unknown>>(
  payload: T,
  fields: readonly string[],
  merchantPrivateKey: string
): Record<string, unknown> {
  const out: Record<string, unknown> = { ...payload };
  for (const field of fields) {
    const value = out[field];
    if (typeof value === "string" && isMerchantEnvelope(value)) {
      out[field] = decryptForMerchant(value, merchantPrivateKey);
    }
  }
  return out;
}
