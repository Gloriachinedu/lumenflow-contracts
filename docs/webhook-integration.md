# Webhook / Off-Chain Notification Integration Guide

This guide explains how to receive real-time notifications of LumenFlow contract events in your backend system using the Stellar Horizon event stream.

---

## Overview

LumenFlow emits Soroban contract events for every significant action (payments, refunds, disputes, etc.). Your backend can subscribe to these events via the Horizon HTTP event stream and trigger webhooks or internal workflows.

The Node.js example in this guide is an outbound Horizon event consumer: it
forwards events to `WEBHOOK_URL`. This repository does not currently contain an
inbound webhook receiver at `webhook/webhook-server.js` or a receiver package
and test suite. Issue #1099's request-body limit needs an owning receiver
implementation before it can be applied and tested safely.

---

## 1. Listening to the Horizon Event Stream

Horizon exposes a Server-Sent Events (SSE) endpoint for contract events:

```
GET https://horizon-testnet.stellar.org/contracts/{CONTRACT_ID}/events
```

For mainnet replace `horizon-testnet.stellar.org` with `horizon.stellar.org`.

### Query parameters

| Parameter | Description |
|-----------|-------------|
| `cursor` | Paging token — use `now` to start from the current ledger, or a saved token to resume |
| `limit` | Max events per page (default 20, max 200) |
| `topic1` | Filter by first topic — use `lumenflow` to receive only LumenFlow events |

### Example stream URL

```
https://horizon-testnet.stellar.org/contracts/{CONTRACT_ID}/events?cursor=now&topic1=lumenflow
```

---

## 2. Verifying Event Authenticity

For webhook deliveries signed by an integration secret, verify the raw request body before parsing it. The SDK expects the `X-LumenFlow-Signature` value in the form `sha256=<64 lowercase or uppercase hex characters>`:

```typescript
import { verifyWebhookSignature } from "@lumenflow/sdk";

const valid = verifyWebhookSignature(rawBody, request.headers["x-lumenflow-signature"], process.env.WEBHOOK_SECRET);
```

`rawBody` must be the original request bytes. The helper uses HMAC-SHA256 and a timing-safe comparison for equal-length digests, returns `false` for a bad secret, payload, or digest length, and throws for an empty secret or malformed signature.

Events delivered via Horizon are signed by the Stellar network validators. To verify an event is genuine:

1. **Check the contract ID** — confirm `contract_id` in the event matches your deployed contract address.
2. **Check the ledger sequence** — events include a `ledger` field; cross-reference with Horizon's `/ledgers/{seq}` endpoint to confirm finality.
3. **Verify the topic** — the first topic must be `lumenflow` and the second must match the expected event name (e.g. `payment_processed`).
4. **Replay protection** — store the `paging_token` of each processed event and reject duplicates (see [Idempotency](#4-idempotency-considerations)).

> **Note:** Horizon itself does not provide a cryptographic signature over event data. For high-value integrations, additionally verify the transaction hash on-chain via `/transactions/{hash}`.

---

## 3. Example Node.js Webhook Server — Filtered by Merchant

LumenFlow payment and refund events include the **merchant address as `topic[2]`**. You can pass this directly as the `topic3` query parameter on the Horizon SSE stream to receive only events for a specific merchant, eliminating client-side filtering.

### Horizon SSE — merchant-filtered stream

```
GET https://horizon-testnet.stellar.org/contracts/{CONTRACT_ID}/events
    ?cursor=now
    &topic1=lumenflow
    &topic2=payment_processed
    &topic3=<merchant-address-xdr-base64>
```

To compute the base64 XDR of a Stellar address:

```javascript
import { Address } from '@stellar/stellar-sdk';

const merchantXdr = Address.fromString('G...MERCHANT_ADDR')
  .toScVal()
  .toXDR('base64');

const url =
  `${HORIZON_URL}/contracts/${CONTRACT_ID}/events` +
  `?cursor=now&topic1=lumenflow&topic2=payment_processed&topic3=${encodeURIComponent(merchantXdr)}`;
```

The following example uses the `eventsource` package to consume the SSE stream and forward events to your webhook endpoint.

Incoming requests are verified against the `X-Stellar-Signature` header using the Horizon public key and the raw request body. Requests with an invalid or missing signature are rejected with HTTP 401. See [docs/webhook-security.md](./webhook-security.md) for a detailed explanation of the verification algorithm.

### Install dependencies

```bash
npm install eventsource node-fetch @stellar/stellar-sdk
```

A `WEBHOOK_SECRET` environment variable holding the Horizon ed25519 public key (hex-encoded, 32 bytes) is **required**. The server will not start without it.

### `webhook-server.js`

```js
const EventSource = require("eventsource");
const fetch = require("node-fetch");
const { Address, scValToNative, xdr } = require("@stellar/stellar-sdk");

const CONTRACT_ID   = process.env.CONTRACT_ID;    // deployed contract address
const MERCHANT_ADDR = process.env.MERCHANT_ADDR;  // your merchant's Stellar address
const WEBHOOK_URL   = process.env.WEBHOOK_URL;    // your backend endpoint
const HORIZON_URL   = process.env.HORIZON_URL || "https://horizon-testnet.stellar.org";

// Encode the merchant address as base64 XDR for the topic3 filter
const merchantTopicXdr = Address.fromString(MERCHANT_ADDR).toScVal().toXDR("base64");

if (!CONTRACT_ID) throw new Error("CONTRACT_ID environment variable is required");
if (!WEBHOOK_URL) throw new Error("WEBHOOK_URL environment variable is required");
if (!WEBHOOK_SECRET) throw new Error("WEBHOOK_SECRET environment variable is required (Horizon ed25519 public key, hex)");

// Decode the public key once at startup
const PUBLIC_KEY = Buffer.from(WEBHOOK_SECRET, "hex");
if (PUBLIC_KEY.length !== 32) {
  throw new Error("WEBHOOK_SECRET must be a 32-byte ed25519 public key encoded as hex");
}

// ── Signature verification ───────────────────────────────────────────────────

/**
 * Verifies the X-Stellar-Signature header against the raw request body.
 *
 * @param {Buffer} rawBody  - Raw (unparsed) request body bytes
 * @param {string} sigHeader - Value of the X-Stellar-Signature header
 * @returns {boolean} true if the signature is valid
 */
function verifySignature(rawBody, sigHeader) {
  if (!sigHeader) return false;
  let sigBytes;
  try {
    sigBytes = Buffer.from(sigHeader, "hex");
  } catch {
    return false;
  }
  if (sigBytes.length !== 64) return false;
  return nacl.sign.detached.verify(
    new Uint8Array(rawBody),
    new Uint8Array(sigBytes),
    new Uint8Array(PUBLIC_KEY)
  );
}

// ── HTTP receiver ────────────────────────────────────────────────────────────
// Listens for forwarded Horizon events posted by a proxy / relay service.

const PORT = process.env.PORT || 3001;

const server = http.createServer((req, res) => {
  if (req.method !== "POST") {
    res.writeHead(405).end("Method Not Allowed");
    return;
  }

  const chunks = [];
  req.on("data", (chunk) => chunks.push(chunk));
  req.on("end", async () => {
    const rawBody = Buffer.concat(chunks);
    const sigHeader = req.headers["x-stellar-signature"];

    if (!verifySignature(rawBody, sigHeader)) {
      console.warn("Rejected request: invalid or missing X-Stellar-Signature");
      res.writeHead(401, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: "Invalid signature" }));
      return;
    }

    let event;
    try {
      event = JSON.parse(rawBody.toString("utf8"));
    } catch {
      res.writeHead(400).end("Bad Request");
      return;
    }

    await handleEvent(event);
    res.writeHead(200).end("OK");
  });
});

server.listen(PORT, () => {
  console.log(`Webhook receiver listening on port ${PORT}`);
});

// ── Horizon SSE consumer ─────────────────────────────────────────────────────

// Resume from a saved cursor, or start from now
let cursor = process.env.CURSOR || "now";

// In-memory idempotency store (use Redis/DB in production)
const processed = new Set();

function buildUrl(eventType) {
  const params = new URLSearchParams({
    cursor,
    topic1: "lumenflow",
    topic2: eventType,
    topic3: merchantTopicXdr,
  });
  return `${HORIZON_URL}/contracts/${CONTRACT_ID}/events?${params}`;
}

function connect(eventType) {
  const es = new EventSource(buildUrl(eventType));

  es.addEventListener("message", async (msg) => {
    const event = JSON.parse(msg.data);
    const token = event.paging_token;

    // Idempotency check
    if (processed.has(token)) return;
    processed.add(token);
    cursor = token; // persist so we can resume after restart

    // Decode the data payload
    const rawVal = xdr.ScVal.fromXDR(event.value.xdr, "base64");
    const data   = scValToNative(rawVal);

    // For payment_processed: data = [order_id, payer, amount]
    // merchant_address is in event.topic[2], already filtered by Horizon
    console.log(`[${eventType}] merchant=${MERCHANT_ADDR}`, data);

    try {
      await fetch(WEBHOOK_URL, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          event:    eventType,
          merchant: MERCHANT_ADDR,
          data,
          ledger:   event.ledger,
          token,
        }),
      });
    } catch (err) {
      console.error("Webhook delivery failed:", err.message);
    }
  });

  es.addEventListener("error", (err) => {
    console.error(`SSE error (${eventType}), reconnecting in 5s:`, err.message);
    es.close();
    setTimeout(() => connect(eventType), 5000);
  });
}

// Subscribe to all merchant-specific event types
[
  "payment_processed",
  "refund_initiated",
  "refund_approved",
  "refund_rejected",
  "refund_executed",
].forEach(connect);
```

### Running the server

```bash
CONTRACT_ID=<your-contract-id> \
MERCHANT_ADDR=G...YOUR_MERCHANT_ADDRESS \
WEBHOOK_URL=https://your-backend.example.com/lumenflow-events \
WEBHOOK_SECRET=<horizon-ed25519-public-key-hex> \
node webhook-server.js
```

> **Security note:** Never commit `WEBHOOK_SECRET` to source control. Store it as an environment variable or in your secrets manager. See [docs/secrets-and-local-env.md](./secrets-and-local-env.md) for guidance.

---

## 4. Idempotency Considerations

Network retries and Horizon reconnections can deliver the same event more than once. Your handler **must** be idempotent.

### Recommended approach

1. **Persist the `paging_token`** of every successfully processed event in a database.
2. Before processing, query the database — if the token already exists, skip the event.
3. Use a database transaction to atomically record the token and apply the business logic.

```js
// Pseudocode
async function handleEvent(event) {
  const token = event.paging_token;
  const alreadyProcessed = await db.events.findOne({ token });
  if (alreadyProcessed) return;

  await db.transaction(async (tx) => {
    await tx.events.insert({ token, processed_at: new Date() });
    await applyBusinessLogic(event, tx);
  });
}
```

### Order IDs as natural idempotency keys

For `payment_processed` events, the `order_id` in the event data is unique per payment. You can use it as a secondary idempotency key in your payments table.

---

## 4b. Verifying Webhook Signatures with the SDK

When LumenFlow delivers a webhook event to your backend, it includes an
`x-lumenflow-signature` header containing a hex-encoded HMAC-SHA256 digest of
the raw request body. The digest is computed using a shared secret you configure
on both sides.

The `@lumenflow/sdk` package provides a `verifyWebhookSignature` helper that
performs a **constant-time** HMAC-SHA256 comparison to prevent timing attacks.

### Usage

```typescript
import { verifyWebhookSignature } from '@lumenflow/sdk';
import express from 'express';

const app = express();

// IMPORTANT: capture the raw body before JSON parsing
app.use('/webhooks/lumenflow', express.raw({ type: 'application/json' }), (req, res) => {
  const rawBody = req.body as Buffer;
  const signature = req.headers['x-lumenflow-signature'] as string;
  const secret = process.env.LUMENFLOW_WEBHOOK_SECRET!;

  try {
    const valid = verifyWebhookSignature(rawBody, signature, secret);
    if (!valid) {
      return res.status(401).json({ error: 'Invalid signature' });
    }
  } catch (err) {
    return res.status(400).json({ error: err.message });
  }

  // Signature is valid — safe to parse and process the event
  const event = JSON.parse(rawBody.toString());
  console.log(`Received event: ${event.topic[1]}`);
  // ... apply business logic with idempotency checks ...
  res.status(200).json({ received: true });
});
```

### API

```typescript
verifyWebhookSignature(
  payload: Buffer | string,
  signature: string,
  secret: string,
): boolean
```

| Parameter | Type | Description |
|-----------|------|-------------|
| `payload` | `Buffer \| string` | Raw webhook request body |
| `signature` | `string` | Hex-encoded HMAC-SHA256 digest from `x-lumenflow-signature` header |
| `secret` | `string` | Shared secret configured on both sides |

**Returns:** `true` if the signature is valid, `false` otherwise.

**Throws** when:
- `payload` is `null` or `undefined`
- `signature` is empty or whitespace-only
- `secret` is empty or whitespace-only

### Security notes

- The helper uses `crypto.timingSafeEqual` to compare the expected and received
  digests in constant time, preventing timing side-channel attacks.
- Always verify the signature on the **raw** request body, before any JSON
  parsing, to ensure the digest matches the exact bytes that were sent.

---

## 5. LumenFlow Events Reference

Payment and refund events expose the merchant address as **`topic[2]`** for server-side filtering.

| Event | topic[1] | topic[2] | Data |
|-------|----------|----------|------|
| `payment_processed` | `payment_processed` | `merchant_address` ✦ | `(order_id, payer, amount)` |
| `refund_initiated` | `refund_initiated` | `merchant_address` ✦ | `(refund_id, order_id)` |
| `refund_approved` | `refund_approved` | `merchant_address` ✦ | `(refund_id, order_id)` |
| `refund_rejected` | `refund_rejected` | `merchant_address` ✦ | `(refund_id, order_id)` |
| `refund_executed` | `refund_executed` | `merchant_address` ✦ | `(refund_id, order_id)` |
| `multisig_initiated` | `multisig_initiated` | — | `payment_id` |
| `multisig_executed` | `multisig_executed` | — | `payment_id` |
| `merchant_registered` | `merchant_registered` | — | `merchant_address` |
| `payment_archived` | `payment_archived` | — | `order_id` |
| `contract_paused` | `contract_paused` | — | `()` or `(reason, lock_until)` |
| `contract_unpaused` | `contract_unpaused` | — | `()` or `("multisig_override",)` |

✦ Filterable via `topic3` on Horizon SSE or the `topics[2]` filter in Soroban RPC.

For the full events reference see [events-reference.md](./events-reference.md).

---

## 6. SDK Helper — `WebhookRelay`

The TypeScript SDK ships a `WebhookRelay` that implements the retry and
deduplication rules described above so you don't have to re-derive them.

```ts
import { WebhookRelay, MemoryDedupeStore } from '@lumenflow/sdk';

const relay = new WebhookRelay({
  // POST the event to your downstream endpoint; return the HTTP status.
  deliver: async (event) => {
    const res = await fetch(WEBHOOK_URL, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(event),
    });
    return { status: res.status };
  },
  // Swap MemoryDedupeStore for a Redis/DB-backed store in production.
  store: new MemoryDedupeStore(),
  maxAttempts: 4,
});

// For each event from the Horizon SSE / RPC poll:
await relay.relay({ pagingToken: event.paging_token, type, topic, value: data, ledger });
```

Semantics:

| Situation | Behaviour |
|-----------|-----------|
| Event already in the dedupe store | Dropped, returns `{ status: 'duplicate' }`, webhook not called |
| Downstream returns 2xx | Key recorded, returns `{ status: 'delivered', attempts }` |
| Downstream returns 408 / 425 / 429 / 5xx, or the request throws | Retried with exponential backoff up to `maxAttempts` |
| Downstream returns any other 4xx (401, 422, …) | Fails fast with `WebhookDeliveryError` — never retried |
| Retry budget exhausted | Throws `WebhookDeliveryError`; the key is **not** recorded, so the event is redelivered on the next poll |

Because a key is only recorded after a successful POST, delivery is
**at-least-once** — your downstream handler must stay idempotent on the event
key (see [Idempotency Considerations](#4-idempotency-considerations)).

---

## 7. Performance Budget and Load Testing

The webhook relay is load-tested to establish a baseline and guard against
regressions. The load test scenario (`scripts/load-test.sh`) drives **1000
webhook events per minute for 5 minutes** (5000 events total) against the relay.

### Performance budget

| Metric | Target |
|--------|--------|
| Sustained throughput | 1000 events/min for 5 minutes |
| P99 delivery latency | < 2 seconds under load |
| Dropped events at target throughput | 0 (zero) |
| Regression alert threshold | P99 increase > 20% vs. recorded baseline |

### How results are used

- Each CI run stores the load test results (latency percentiles, throughput,
  drop count) as a build artifact so results are comparable across runs.
- The recorded baseline P99 is compared on every run. If P99 increases by more
  than 20% relative to the baseline, the run raises a performance regression
  alert.
- A run that drops any event at the target throughput, or whose P99 exceeds
  2 seconds, fails the budget regardless of the baseline comparison.

If you operate your own relay, use the same budget as a starting point: size
your downstream endpoint and dedupe store so that sustained bursts of
~17 events/second are absorbed without retries or drops.

---

## 7b. Replaying Missed Webhook Deliveries

If your backend was down or unreachable and missed webhook deliveries, you can
ask the relay to replay the events for a specific time range instead of running
`scripts/replay-events.sh` by hand.

### Endpoint

```
POST /webhooks/replay?from=${timestamp}&to=${timestamp}
```

| Query parameter | Description |
|-----------------|-------------|
| `from` | Start of the replay window (inclusive), as a Unix timestamp in seconds |
| `to` | End of the replay window (inclusive), as a Unix timestamp in seconds |

Both parameters are required and must satisfy `from <= to`.

### Authentication

The endpoint requires your **merchant API key**. Send it in the
`Authorization` header:

```bash
curl -X POST \
  "https://relay.example.com/webhooks/replay?from=1735689600&to=1735776000" \
  -H "Authorization: Bearer $LUMENFLOW_API_KEY"
```

Requests with a missing or invalid API key are rejected with HTTP 401. Replays
are always scoped to the merchant that owns the API key — you can only replay
your own events.

### Limits and behaviour

| Rule | Value |
|------|-------|
| Maximum replay window | 72 hours (`to - from <= 259200` seconds) |
| Rate limit | 1 replay request per merchant per 10 minutes |
| Ordering | Events are replayed in ascending ledger / event order |
| Deduplication | Events whose IDs were already delivered to your endpoint are skipped |

- A window longer than 72 hours is rejected with HTTP 400.
- A second request within 10 minutes of the previous one is rejected with
  HTTP 429; retry after the `Retry-After` header value.
- Replay is **idempotent**: the relay checks each event ID against its record
  of already-delivered events and only re-delivers the ones you missed. Your
  handler should still keep its own idempotency checks (see
  [Idempotency Considerations](#4-idempotency-considerations)).
- Replayed deliveries carry the same `x-lumenflow-signature` header as live
  deliveries, so your existing signature verification works unchanged.

### When to use replay vs. `scripts/replay-events.sh`

- **Use the replay API** for routine recovery after a short outage (up to 72
  hours) — it is authenticated, rate-limited, deduplicated, and requires no
  operator access to the relay host.
- **Use `scripts/replay-events.sh`** only for operator-side maintenance, such as
  backfilling events older than the 72-hour window or replaying across multiple
  merchants during an incident.

---

## 8. Further Resources

- [Stellar Horizon API — Contract Events](https://developers.stellar.org/docs/data/horizon/api-reference/resources/contract-events)
- [Soroban Events](https://developers.stellar.org/docs/learn/encyclopedia/contract-development/events)
- [Stellar Friendbot (testnet funding)](https://friendbot.stellar.org)


## Troubleshooting

LumenFlow does not expose custom webhooks. Integrators should watch on-chain activity via Stellar Horizon API contract events or Soroban events.

### Failure / Edge Cases
- No events received: confirm correct contract ID and network (testnet vs mainnet).
- Missed events during downtime: track the last processed ledger and backfill via Horizon's paginated event history.
- Friendbot is testnet-only funding, not for production integration.
