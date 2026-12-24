# Privacy Impact — Webhook PII Field Encryption

## Overview

Off-chain webhook payloads delivered to merchant endpoints previously included payer addresses and memos in plaintext. As of issue #1659, fields classified as Personally Identifiable Information (PII) are encrypted with the merchant's public key before delivery, and each payload is minimized to only the fields relevant to its event type.

This document describes the encryption scheme, the field minimization behavior, the SDK helper used for decryption, and the responsibilities that fall on merchants.

## PII Classification

The following webhook payload fields are classified as PII and are encrypted before delivery:

| Field | Description |
| --- | --- |
| `payerAddress` | The on-chain address of the payer associated with the event |
| `memo` | Free-form memo text supplied with the payment |

All other fields (event type, timestamps, amounts, transaction hashes, and identifiers) remain in plaintext so that merchants can route and index events without decrypting them.

## Encryption Scheme

PII fields are encrypted using the merchant's public key with a hybrid envelope scheme:

1. A fresh, random symmetric data key is generated for each webhook delivery.
2. Each PII field value is encrypted with that data key using an authenticated cipher (AES-256-GCM). The ciphertext, nonce, and authentication tag are stored together.
3. The data key is encrypted with the merchant's public key (RSA-OAEP with SHA-256, or the equivalent scheme configured for the merchant's key pair).
4. The payload carries the encrypted data key alongside the encrypted fields, so the merchant can recover the data key with their private key and then decrypt each field.

Because a new data key is generated per delivery, ciphertexts are not reusable across events, and compromise of a single data key does not expose other payloads. The authenticated cipher ensures that tampering with a ciphertext is detected on decryption.

Encrypted fields are represented in the payload as structured objects containing the ciphertext, nonce, and tag (and, at the payload level, the encrypted data key), rather than as raw strings. Consumers should treat these objects as opaque and pass them to the SDK helper described below.

## Per-Event-Type Field Minimization

Before encryption, every webhook payload is passed through `fieldMinimization.ts`, which removes fields that are not relevant to the event type being delivered. This limits the amount of data transmitted to, and stored by, merchant endpoints to what the event actually requires.

Minimization is applied per event type: each event type declares the set of fields it is permitted to carry, and any field outside that set is stripped from the payload. Minimization runs before encryption, so fields that are removed are never transmitted in any form — neither plaintext nor ciphertext.

Merchants should not assume that a field present in one event type will be present in another. Handlers should be written defensively and check for field presence rather than relying on a fixed payload shape.

## Decrypting with the SDK Helper

The SDK exposes a `decryptForMerchant` helper that takes a received webhook payload and the merchant's private key and returns the payload with PII fields restored to plaintext:

```ts
import { decryptForMerchant } from '@sdk/security/dataEncryption';

const decrypted = decryptForMerchant(receivedPayload, merchantPrivateKey);
// decrypted.payerAddress and decrypted.memo are now plaintext
```

The helper:

- Recovers the per-delivery data key using the merchant's private key.
- Decrypts each encrypted PII field with that data key.
- Verifies the authentication tag for each field and throws if verification fails.
- Leaves non-PII fields untouched.

Decryption should be performed only after the payload's authenticity has been established through the webhook signature verification flow. Merchants should decrypt as close to the point of use as possible and avoid persisting decrypted PII longer than necessary.

## Merchant Responsibilities

The security of this scheme depends on the merchant managing their key pair correctly. Merchants are responsible for:

### Key generation

- Generate a key pair dedicated to webhook PII decryption. Do not reuse keys used for other purposes.
- Use a key size and algorithm supported by the SDK's encryption module (for example, RSA-2048 or stronger with OAEP/SHA-256).
- Register the public key with the platform so that webhook payloads are encrypted for that key. The private key must never leave the merchant's control.

### Key storage

- Store the private key in a secrets manager, HSM, or equivalent protected store. Do not commit it to source control, embed it in client-side code, or log it.
- Restrict access to the private key to the services that perform webhook decryption, following least-privilege principles.
- Ensure decrypted PII is handled according to the merchant's own data protection obligations and is not written to logs or analytics systems.

### Key rotation

- Rotate the key pair periodically and immediately if a private key is suspected to be compromised.
- During rotation, register the new public key with the platform and keep the previous private key available only long enough to decrypt in-flight payloads encrypted under the old key.
- Retire the old private key once the rotation window has passed, and confirm that no undelivered payloads remain encrypted under it.
- Because payloads are encrypted with the public key active at delivery time, merchants must be able to identify which key a payload was encrypted for (for example, by key identifier) in order to select the correct private key during a rotation window.

## Privacy Impact Summary

- **Data minimization:** Fields irrelevant to an event type are removed before transmission, reducing the PII exposed to merchant endpoints and any intermediaries.
- **Confidentiality in transit and at rest at the endpoint:** Payer addresses and memos are encrypted end-to-end to the merchant's public key, so they are not readable by the platform's delivery infrastructure, proxies, or logs that capture payload bodies.
- **Access control:** Only holders of the merchant's private key can recover PII, tying access to the merchant's key management controls.
- **Residual exposure:** Non-PII fields remain in plaintext by design. Metadata such as event timing and amounts may still be correlatable. Merchants remain responsible for the security of decrypted data within their own systems.