import { randomBytes, generateKeyPairSync } from "crypto";
import {
  encryptField,
  decryptField,
  isEncryptedEnvelope,
  rotateEnvelope,
  Keyring,
  encryptForMerchant,
  decryptForMerchant,
  encryptPiiFields,
  decryptPiiFields,
} from "../../security/dataEncryption";

const k1 = { keyId: "k1", key: randomBytes(32) };
const k2 = { keyId: "k2", key: randomBytes(32) };

describe("dataEncryption", () => {
  it("round-trips a sensitive field", () => {
    const ring: Keyring = { primary: k1 };
    const env = encryptField("DE89 3704 0044 0532 0130 00", ring);
    expect(isEncryptedEnvelope(env)).toBe(true);
    expect(env).not.toContain("3704");
    expect(decryptField(env, ring)).toBe("DE89 3704 0044 0532 0130 00");
  });

  it("produces a fresh IV each call (distinct ciphertext for same input)", () => {
    const ring: Keyring = { primary: k1 };
    expect(encryptField("x", ring)).not.toBe(encryptField("x", ring));
  });

  it("decrypts an old envelope after key rotation", () => {
    const oldRing: Keyring = { primary: k1 };
    const env = encryptField("secret", oldRing);
    const newRing: Keyring = {
      primary: k2,
      previous: [{ ...k1, active: false }],
    };
    expect(decryptField(env, newRing)).toBe("secret");
    const rotated = rotateEnvelope(env, newRing);
    expect(rotated).toContain(".k2.");
  });

  it("rejects a tampered ciphertext", () => {
    const ring: Keyring = { primary: k1 };
    const env = encryptField("secret", ring);
    const tampered = env.slice(0, -2) + (env.endsWith("AA") ? "BB" : "AA");
    expect(() => decryptField(tampered, ring)).toThrow();
  });

  it("throws when the keyId is not in the keyring", () => {
    const env = encryptField("x", { primary: k1 });
    expect(() => decryptField(env, { primary: k2 })).toThrow(/no key/);
  });

  it("rejects an under-sized key", () => {
    expect(() =>
      encryptField("x", { primary: { keyId: "bad", key: Buffer.alloc(8) } })
    ).toThrow(/AES-256/);
  });
});

describe("merchant field-level encryption", () => {
  const merchant = generateKeyPairSync("rsa", {
    modulusLength: 2048,
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
  });
  const otherMerchant = generateKeyPairSync("rsa", {
    modulusLength: 2048,
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
  });

  it("round-trips a value encrypted for the merchant", () => {
    const env = encryptForMerchant("GABC123PAYERADDRESS", merchant.publicKey);
    expect(isEncryptedEnvelope(env)).toBe(true);
    expect(decryptForMerchant(env, merchant.privateKey)).toBe(
      "GABC123PAYERADDRESS"
    );
  });

  it("does not leak plaintext PII in the ciphertext", () => {
    const payer = "GABC123PAYERADDRESS";
    const memo = "invoice-42-secret";
    const env = encryptForMerchant(payer, merchant.publicKey);
    expect(env).not.toContain(payer);
    expect(env).not.toContain("PAYERADDRESS");
    const memoEnv = encryptForMerchant(memo, merchant.publicKey);
    expect(memoEnv).not.toContain(memo);
    expect(memoEnv).not.toContain("secret");
  });

  it("rejects decryption with the wrong private key", () => {
    const env = encryptForMerchant("GABC123PAYERADDRESS", merchant.publicKey);
    expect(() => decryptForMerchant(env, otherMerchant.privateKey)).toThrow();
  });

  it("rejects a tampered envelope", () => {
    const env = encryptForMerchant("GABC123PAYERADDRESS", merchant.publicKey);
    const tampered = env.slice(0, -2) + (env.endsWith("AA") ? "BB" : "AA");
    expect(() => decryptForMerchant(tampered, merchant.privateKey)).toThrow();
  });

  it("encrypts payer address and memo while preserving non-PII fields", () => {
    const payload = {
      eventType: "payment.completed",
      amount: "100.00",
      currency: "USD",
      payerAddress: "GABC123PAYERADDRESS",
      memo: "invoice-42-secret",
    };
    const encrypted = encryptPiiFields(payload, merchant.publicKey);
    expect(encrypted.amount).toBe("100.00");
    expect(encrypted.currency).toBe("USD");
    expect(encrypted.eventType).toBe("payment.completed");
    expect(encrypted.payerAddress).not.toBe(payload.payerAddress);
    expect(encrypted.memo).not.toBe(payload.memo);
    expect(JSON.stringify(encrypted)).not.toContain("GABC123PAYERADDRESS");
    expect(JSON.stringify(encrypted)).not.toContain("invoice-42-secret");

    const decrypted = decryptPiiFields(encrypted, merchant.privateKey);
    expect(decrypted).toEqual(payload);
  });
});
