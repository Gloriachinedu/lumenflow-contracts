# @lumenflow/sdk

TypeScript SDK for the LumenFlow Soroban smart contract on Stellar.

## Installation

```bash
npm install @lumenflow/sdk
```

## Quality & Testing

### Differential Testing

The SDK is **differentially tested** against the raw `@stellar/stellar-sdk` library on every PR and weekly on Mondays. Differential tests call each SDK method _and_ the equivalent direct `stellar-sdk` invocation, then compare the results byte-for-byte. Any discrepancy — wrong XDR encoding, wrong field name, off-by-one in serialization — causes the test to fail with a descriptive diff showing exactly which bytes differ.

The differential test suite lives in `sdk/src/tests/differential.test.ts` and is tagged `@differential`. Run it locally:

```bash
cd sdk
npm test -- --testPathPattern="differential" --verbose
```

The CI workflow `.github/workflows/differential-tests.yml` runs the full suite weekly (Monday 08:00 UTC) and on every pull request. Test results and coverage are uploaded as build artifacts.

---

## Quick Start

Get from zero to your first successful payment in under 10 minutes using the testnet.

> **Prefer a walkthrough?** Watch the [SDK integration video walkthrough](https://www.youtube.com/watch?v=SDK_INTEGRATION_VIDEO_ID) for a step-by-step Node.js integration demo. A written transcript is available at [`docs/sdk-integration-transcript.md`](../docs/sdk-integration-transcript.md) for accessibility.

### Step 1: Install

```bash
npm install @lumenflow/sdk @stellar/stellar-sdk
```

> **Need testnet XLM?** Fund your account via the [Stellar Friendbot](https://friendbot.stellar.org/?addr=YOUR_ADDRESS).

### Step 2: Initialize the Client

```typescript
// quickstart.ts
import { LumenFlowClient } from '@lumenflow/sdk';
import { Keypair } from '@stellar/stellar-sdk';

// Replace with your deployed testnet contract ID
const CONTRACT_ID = 'CC...'; // e.g. from scripts/deploy.sh output

const client = new LumenFlowClient({
  contractId: CONTRACT_ID,
  rpcUrl: 'https://soroban-testnet.stellar.org',
  networkPassphrase: 'Test SDF Network ; September 2015',
});

// Set the signer — used to authorize all state-changing contract calls
const adminKeypair = Keypair.fromSecret('S...'); // your admin account secret
client.setSigner(async (tx) => {
  tx.sign(adminKeypair);
  return tx;
});
```

### Step 3: Register a Merchant

```typescript
import { LumenFlowClient, MerchantCategory } from '@lumenflow/sdk';
import { Keypair } from '@stellar/stellar-sdk';

const merchantKeypair = Keypair.fromSecret('S...'); // merchant account secret

// Switch signer to merchant account for registration
client.setSigner(async (tx) => {
  tx.sign(merchantKeypair);
  return tx;
});

// Check if already registered
const isRegistered = await client.isRegistered(merchantKeypair.publicKey());

if (!isRegistered) {
  await client.registerMerchant(
    merchantKeypair.publicKey(),
    'My Test Store',
    'Selling digital goods on Stellar',
    'support@myteststore.example.com',
    MerchantCategory.Retail,
  );
  console.log('Merchant registered:', merchantKeypair.publicKey());
}
```

### Step 4: Submit a Payment

```typescript
import { LumenFlowClient } from '@lumenflow/sdk';
import { Keypair } from '@stellar/stellar-sdk';
import { signPaymentPayload } from '@lumenflow/sdk/signPaymentPayload';

const payerKeypair = Keypair.fromSecret('S...'); // payer account secret

// Switch signer to payer for payment
client.setSigner(async (tx) => {
  tx.sign(payerKeypair);
  return tx;
});

const orderId = `ORDER_${Date.now()}`;
const amount = 1000n; // in token's smallest unit (stroops for XLM)

// The contract requires an ed25519 signature over the payment payload.
// Use signPaymentPayload to build and sign the canonical payload.
const { signature, publicKey } = await signPaymentPayload({
  networkPassphrase: 'Test SDF Network ; September 2015',
  contractId: CONTRACT_ID,
  merchantAddress: merchantKeypair.publicKey(),
  orderId,
  amount,
  merchantSecretKey: merchantKeypair.rawSecretKey(), // merchant signs the payment
});

await client.processPaymentWithSignature(
  payerKeypair.publicKey(),
  orderId,
  merchantKeypair.publicKey(),
  TOKEN_ADDRESS, // e.g. testnet USDC SAC address
  amount,
  'Quickstart test payment',
  null, // tags
  signature,
  publicKey,
);

console.log('Payment submitted! Order ID:', orderId);
```

### Step 5: Check Payment History

```typescript
// Retrieve payment history for the merchant
const history = await client.getMerchantPaymentHistory(
  merchantKeypair.publicKey(),
  null,  // cursor (null = start from beginning)
  10,    // limit
  null,  // filter
  'Date',
  'Descending',
);

console.log(`Found ${history.payments.length} payment(s):`);
for (const payment of history.payments) {
  console.log(`  ${payment.order_id}: ${payment.amount} — ${payment.status}`);
}

// Look up the specific payment you just submitted
const receipt = await client.getPaymentSummary(orderId);
console.log('Receipt:', receipt);
```

### Full end-to-end example

A complete runnable script combining all steps above is available in the
[smoke test](../scripts/smoke_test.sh). For TypeScript examples with error
handling and retry logic, see [`sdk/tests/integration.test.ts`](tests/integration.test.ts).

For batch payments (up to 10 items in one transaction), see
[`docs/batch-payments.md`](../docs/batch-payments.md).

---

## API Reference

> **Generated API docs:** Full TypeDoc-generated reference documentation for every exported type, interface, and enum (including JSDoc descriptions and `@property` tags from `src/types.ts`) is published at [`docs/api/index.html`](docs/api/index.html). Regenerate it locally with `npm run docs` (TypeDoc) after changing any exported type.

### Configuration

#### `new LumenFlowClient(config: ClientConfig)`

| Parameter | Type | Description |
|---|---|---|
| `contractId` | `string` | Deployed contract address |
| `rpcUrl` | `string` | Soroban RPC endpoint URL |
| `networkPassphrase` | `string` | Stellar network passphrase |
| `signer` | `Signer?` | Optional transaction signing function |

#### `client.setSigner(signer: Signer): void`

Set or replace the signing function. Required for all state-changing operations.

```typescript
client.setSigner(async (tx) => {
  tx.sign(keypair);
  return tx;
});
```

### Client lifecycle

Each `LumenFlowClient` owns the event pollers started by `client.subscribe(...)`.
Long-lived single-page apps that create more than one client (for example
during hot-module replacement in development) should release the old one:

```typescript
const client = new LumenFlowClient({ contractId, rpcUrl, networkPassphrase });

const unsubscribe = client.subscribe("payment_completed", (event) => {
  console.log(event);
});

// Stop polling when the client is no longer needed.
client.destroy();

// Any later call throws a LumenFlowError with code `ClientDestroyed`.
```

`destroy()` is idempotent. It stops every active subscription and clears its
interval; calling a contract method or `subscribe()` afterwards throws
`LumenFlowError` with `PaymentErrorCode.ClientDestroyed` (code `74`). Check
`client.isDestroyed` to see whether a client has already been released.

---

### Admin

#### `setAdmin(admin: string): Promise<void>`

One-time admin initialisation. Fails if an admin is already set.

| Parameter | Type | Description |
|---|---|---|
| `admin` | `string` | Address to designate as contract administrator |

```typescript
await client.setAdmin(keypair.publicKey());
```

#### `transferAdmin(currentAdmin: string, newAdmin: string): Promise<void>`

Transfer admin rights to a new address.

```typescript
await client.transferAdmin(currentAdmin, newAdmin);
```

#### `setPaymentCleanupPeriod(admin: string, period: bigint): Promise<void>`

Set minimum age (seconds) before a payment is eligible for cleanup.

```typescript
await client.setPaymentCleanupPeriod(adminAddress, 7776000n); // 90 days
```

#### `setLargePaymentThreshold(admin: string, threshold: bigint): Promise<void>`

Set the threshold (in stroops) above which a payment triggers a suspicious-activity event.

```typescript
await client.setLargePaymentThreshold(adminAddress, 100_000_000n);
```

#### `setMaxRefundsPerOrder(admin: string, max: number): Promise<void>`

Set the maximum number of refunds allowed per order.

```typescript
await client.setMaxRefundsPerOrder(adminAddress, 5);
```

---

### MerchantCategory

`MerchantCategory` is a tagged union type that mirrors the Rust contract's enum.
Simple variants are plain string literals; the `Custom` variant carries an
arbitrary label (1–32 characters).

```typescript
// Simple variants — use the string literal directly or the namespace helper
const category: MerchantCategory = "Retail";        // plain string
const category: MerchantCategory = MerchantCategory.Food; // namespace helper

// Custom variant — use an object with a Custom key
const category: MerchantCategory = { Custom: "Handmade" };

// Or use the namespace helper for Custom
const category: MerchantCategory = MerchantCategory.custom("Handmade");
```

Available simple variants: `"Retail"` | `"Food"` | `"Services"` | `"Digital"` | `"Other"`

The `Custom` label must be non-empty and at most 32 characters. Passing an empty
string or a string longer than 32 characters throws synchronously before any RPC
call is made.

---

### Merchant Management

#### `registerMerchant(merchantAddress, name, description, contactInfo, category): Promise<void>`

Register a new merchant. The caller must be the merchant address.

| Parameter | Type | Description |
|---|---|---|
| `merchantAddress` | `string` | Merchant's Stellar address |
| `name` | `string` | Display name |
| `description` | `string` | Business description |
| `contactInfo` | `string` | Contact email or URL |
| `category` | `MerchantCategory` | A simple variant string or `{ Custom: string }` for a custom category |

```typescript
// Register with a standard category
await client.registerMerchant(
  keypair.publicKey(),
  'My Store',
  'Best prices in town',
  'support@mystore.com',
  MerchantCategory.Retail,
);

// Register with a custom category
await client.registerMerchant(
  keypair.publicKey(),
  'Artisan Goods',
  'Handcrafted items from local artisans',
  'hello@artisan.com',
  { Custom: 'Handmade' },
);
```

#### `updateMerchant(merchantAddress, name, description, contactInfo, category): Promise<void>`

Update an existing merchant profile. The caller must be the merchant address.

| Parameter | Type | Description |
|---|---|---|
| `merchantAddress` | `string` | Merchant's Stellar address |
| `name` | `string` | Updated display name |
| `description` | `string` | Updated business description |
| `contactInfo` | `string` | Updated contact email or URL |
| `category` | `MerchantCategory` | Updated category — any simple variant or `{ Custom: string }` |

```typescript
// Update to a custom category
await client.updateMerchant(
  keypair.publicKey(),
  'Artisan Goods',
  'Handcrafted & vintage items',
  'hello@artisan.com',
  { Custom: 'Handmade' },
);

// Update back to a standard category
await client.updateMerchant(
  keypair.publicKey(),
  'Artisan Goods',
  'Online marketplace',
  'hello@artisan.com',
  MerchantCategory.Digital,
);
```

#### `getMerchant(merchantAddress: string): Promise<Merchant>`

Retrieve merchant profile.

```typescript
const merchant = await client.getMerchant(merchantAddress);
console.log(merchant.name, merchant.verified, merchant.totalReceived);
```

**Returns:** [`Merchant`](#merchant)

#### `setPayoutAddress(merchantAddress: string, payoutAddress: string | null): Promise<void>`

Set (or clear) a separate settlement address for the merchant. When set, all token
transfers on payments to this merchant are sent to `payoutAddress` instead of the
merchant's registered wallet address — useful for routing settlements to cold storage.
Callable only by the merchant. Pass `null` to revert to the registered address.

| Parameter | Type | Description |
|---|---|---|
| `merchantAddress` | `string` | Merchant's Stellar address (must be the caller) |
| `payoutAddress` | `string \| null` | Override settlement address, or `null` to clear |

```typescript
// Route settlements to a cold-storage address
await client.setPayoutAddress(merchantAddress, coldStorageAddress);

// Revert to the registered merchant address
await client.setPayoutAddress(merchantAddress, null);
```

The current override is exposed on the merchant profile as `payoutAddress`
(see [`Merchant`](#merchant)).

#### `isRegistered(merchantAddress: string): Promise<boolean>`

Check whether an address has a registered merchant profile.

```typescript
const registered = await client.isRegistered(address);
```

#### `deactivateMerchant(admin: string, merchantAddress: string): Promise<void>`

Deactivate a merchant (admin only).

```typescript
await client.deactivateMerchant(adminAddress, merchantAddress);
```

#### `verifyMerchant(admin: string, merchantAddress: string): Promise<void>`

Mark a merchant as verified (admin only).

```typescript
await client.verifyMerchant(adminAddress, merchantAddress);
```

#### `unverifyMerchant(admin: string, merchantAddress: string): Promise<void>`

Remove merchant verification (admin only).

```typescript
await client.unverifyMerchant(adminAddress, merchantAddress);
```

---

### Payment Processing

#### `processPaymentWithSignature(payer, orderId, merchantAddress, tokenAddress, amount, memo, tags, signature, merchantPublicKey, externalId?): Promise<void>`

Process a payment verified by an ed25519 merchant signature.

| Parameter | Type | Description |
|---|---|---|
| `payer` | `string` | Payer's Stellar address |
| `orderId` | `string` | Unique order identifier |
| `merchantAddress` | `string` | Merchant's Stellar address |
| `tokenAddress` | `string` | SAC token contract address |
| `amount` | `bigint` | Amount in stroops |
| `memo` | `string` | Payment memo |
| `tags` | `string[] \| null` | Optional tags |
| `signature` | `Buffer` | 64-byte ed25519 signature |
| `merchantPublicKey` | `Buffer` | 32-byte ed25519 public key |
| `externalId` | `string \| null` | Optional external order ID (e.g. Shopify/SAP order number) indexed for lookup via `getPaymentByExternalId` |

```typescript
import { signPaymentPayload } from '@lumenflow/sdk';

const { signature, publicKey } = signPaymentPayload(
  merchantKeypair,
  orderId,
  merchantAddress,
  tokenAddress,
  amount,
);

await client.processPaymentWithSignature(
  payerAddress,
  'ORDER-001',
  merchantAddress,
  tokenAddress,
  10_000_000n,
  'Invoice #001',
  ['retail'],
  signature,
  publicKey,
);
```

#### `processPaymentWithNonce(payer, orderId, merchantAddress, tokenAddress, amount, memo, tags, nonce, externalId?): Promise<void>`

Process a payment using a sequential nonce for replay protection.

| Parameter | Type | Description |
|---|---|---|
| `payer` | `string` | Payer's Stellar address |
| `orderId` | `string` | Unique order identifier |
| `merchantAddress` | `string` | Merchant's Stellar address |
| `tokenAddress` | `string` | SAC token contract address |
| `amount` | `bigint` | Amount in stroops |
| `memo` | `string` | Payment memo |
| `tags` | `string[] \| null` | Optional tags |
| `nonce` | `bigint` | Sequential nonce starting at `0`. Increment by 1 for each payment from this payer. Reuse is rejected with `InvalidNonce`. |
| `externalId` | `string \| null` | Optional external order ID (e.g. Shopify/SAP order number) indexed for lookup via `getPaymentByExternalId` |

```typescript
// First payment: nonce = 0n
await client.processPaymentWithNonce(
  payerAddress,
  'ORDER-002',
  merchantAddress,
  tokenAddress,
  5_000_000n,
  'Coffee',
  null,
  0n,
);

// Second payment: nonce = 1n
await client.processPaymentWithNonce(
  payerAddress,
  'ORDER-003',
  merchantAddress,
  tokenAddress,
  5_000_000n,
  'Tea',
  null,
  1n,
);
```

## Requirements

| Tool | Version |
|------|---------|
| Node.js | ≥ 18 |
| TypeScript | ≥ 5.0 |

## Installation

```bash
# npm
npm install @lumenflow/sdk

# yarn
yarn add @lumenflow/sdk

# pnpm
pnpm add @lumenflow/sdk
```

## Build

```bash
# Install dev dependencies first
npm install

Execute up to 10 signature-verified payments atomically. All succeed or all fail.

```typescript
await client.batchPayment(payerAddress, [
  {
    orderId: 'ORDER-010',
    merchantAddress,
    tokenAddress,
    amount: 1_000_000n,
    memo: 'Item A',
    signature: sig1,
    merchantPublicKey: pubKey,
  },
  {
    orderId: 'ORDER-011',
    merchantAddress,
    tokenAddress,
    amount: 2_000_000n,
    memo: 'Item B',
    signature: sig2,
    merchantPublicKey: pubKey,
  },
]);
```

> **Error recovery:** If a batch fails, all items are atomically reverted and can be safely retried with the same `order_id` values. For guidance on identifying the offending item, retry logic, and splitting batches for partial-success semantics, see [docs/batch-payments.md — Error Recovery Patterns](../docs/batch-payments.md#16-error-recovery-patterns).

#### `getPaymentById(caller: string, orderId: string): Promise<PaymentOrder>`

Retrieve full payment details. Caller must be the payer, merchant, or admin.

```typescript
const payment = await client.getPaymentById(callerAddress, 'ORDER-001');
console.log(payment.status, payment.amount, payment.refundedAmount);
```

**Returns:** [`PaymentOrder`](#paymentorder)

#### `getPaymentSummary(orderId: string): Promise<PaymentSummary>`

Retrieve a public summary of a payment (no auth required). This read-only query works without configuring a signer.

```typescript
const summary = await client.getPaymentSummary('ORDER-001');
```

**Returns:** [`PaymentSummary`](#paymentsummary)

#### `getPaymentByExternalId(merchant: string, externalId: string): Promise<PaymentOrder>`

Look up a payment by the merchant's own external order ID (e.g. a Shopify or SAP
order number) instead of the LumenFlow `orderId`. Backed by the contract's
`ExternalIdIndex(merchant, external_id) → order_id` secondary index. Read-only and
requires no signer.

| Parameter | Type | Description |
|---|---|---|
| `merchant` | `string` | Merchant's Stellar address |
| `externalId` | `string` | External order ID supplied when the payment was processed |

```typescript
// Store the external order ID when submitting the payment
await client.processPaymentWithNonce(
  payerAddress,
  'ORDER-001',
  merchantAddress,
  tokenAddress,
  10_000_000n,
  'Shopify order #1001',
  null,
  0n,
  'shopify-1001',
);

// Later, reconcile by your own order ID
const payment = await client.getPaymentByExternalId(merchantAddress, 'shopify-1001');
console.log(payment.orderId, payment.amount, payment.status);
```

**Returns:** [`PaymentOrder`](#paymentorder)

#### `updatePaymentStatus(caller: string, orderId: string, refundedAmount: bigint): Promise<void>`

Update the refunded amount on a payment record. Caller must be merchant or admin.

```typescript
await client.updatePaymentStatus(merchantAddress, 'ORDER-001', 500_000n);
```

#### `archivePaymentRecord(admin: string, orderId: string): Promise<void>`

Remove a payment record from storage (admin only).

```typescript
await client.archivePaymentRecord(adminAddress, 'ORDER-001');
```

#### `cleanupExpiredPayments(admin: string): Promise<number>`

Delete all payment records older than the configured cleanup period. Returns the count removed.

```typescript
const removed = await client.cleanupExpiredPayments(adminAddress);
```

---

### Payment History Queries

#### `getMerchantPaymentHistory(merchant, cursor, limit, filter, sortField, sortOrder): Promise<PaymentPage>`

Retrieve paginated payment history for a merchant.

| Parameter | Type | Description |
|---|---|---|
| `merchant` | `string` | Merchant address |
| `cursor` | `string \| null` | Order ID to start from, or `null` for first page |
| `limit` | `number` | Max results (1–100) |
| `filter` | `PaymentFilter \| null` | Optional filter criteria |
| `sortField` | `SortField` | `Date` or `Amount` |
| `sortOrder` | `SortOrder` | `Ascending` or `Descending` |

```typescript
const page = await client.getMerchantPaymentHistory(
  merchantAddress,
  null,
  20,
  { status: StatusFilter.Completed },
  SortField.Date,
  SortOrder.Descending,
);

for (const p of page.payments) {
  console.log(p.orderId, p.amount);
}

// Fetch next page
if (page.nextCursor) {
  const next = await client.getMerchantPaymentHistory(
    merchantAddress,
    page.nextCursor,
    20,
    null,
    SortField.Date,
    SortOrder.Descending,
  );
}
```

**Returns:** [`PaymentPage`](#paymentpage)

#### `getPayerPaymentHistory(payer, cursor, limit, filter, sortField, sortOrder): Promise<PaymentPage>`

Retrieve paginated payment history for a payer. Same signature as `getMerchantPaymentHistory`.

```typescript
const page = await client.getPayerPaymentHistory(
  payerAddress,
  null,
  10,
  { amountMin: 1_000_000n, status: StatusFilter.Any },
  SortField.Amount,
  SortOrder.Ascending,
);
```

#### `getGlobalPaymentStats(admin, dateStart?, dateEnd?): Promise<GlobalStats>`

Retrieve platform-wide statistics (admin only).

```typescript
const stats = await client.getGlobalPaymentStats(
  adminAddress,
  1_700_000_000n, // optional Unix timestamp range
  1_720_000_000n,
);
console.log(stats.totalPayments, stats.totalVolume);
```

**Returns:** [`GlobalStats`](#globalstats)

---

### Refunds

#### `initiateRefund(caller, refundId, orderId, amount, reason): Promise<void>`

Open a refund request. Caller must be the payer or merchant.

| Parameter | Type | Description |
|---|---|---|
| `caller` | `string` | Payer or merchant address |
| `refundId` | `string` | Unique refund identifier |
| `orderId` | `string` | Order to refund |
| `amount` | `bigint` | Refund amount (≥ min refund amount, cumulative ≤ original amount) |
| `reason` | `string` | Reason for refund |

```typescript
await client.initiateRefund(
  payerAddress,
  'REFUND-001',
  'ORDER-001',
  5_000_000n,
  'Item not as described',
);
```

#### `approveRefund(caller: string, refundId: string): Promise<void>`

Approve a pending refund. Caller must be the merchant or admin.

```typescript
await client.approveRefund(merchantAddress, 'REFUND-001');
```

#### `rejectRefund(caller: string, refundId: string): Promise<void>`

Reject a pending refund. Caller must be the merchant or admin.

```typescript
await client.rejectRefund(merchantAddress, 'REFUND-001');
```

#### `executeRefund(refundId: string): Promise<void>`

Execute an approved refund (transfers tokens back to payer). Caller must be the merchant.

```typescript
await client.executeRefund('REFUND-001');
```

#### `getRefund(refundId: string): Promise<RefundRecord>`

Retrieve refund details.

```typescript
const refund = await client.getRefund('REFUND-001');
console.log(refund.status, refund.amount);
```

**Returns:** [`RefundRecord`](#refundrecord)

#### `disputeRefund(payer: string, refundId: string, evidence: string): Promise<void>`

Open a dispute on a rejected refund.

```typescript
await client.disputeRefund(payerAddress, 'REFUND-001', 'Proof of non-delivery attached');
```

#### `resolveDispute(admin: string, refundId: string, outcome: DisputeOutcome): Promise<void>`

Resolve a disputed refund (admin only).

```typescript
await client.resolveDispute(adminAddress, 'REFUND-001', DisputeOutcome.FavorPayer);
```

---

### Multi-Signature Payments

#### `initiateMultisigPayment(initiator, paymentId, merchantAddress, tokenAddress, amount, signers, requiredSignatures): Promise<void>`

Create a multisig payment requiring threshold approval before execution.

| Parameter | Type | Description |
|---|---|---|
| `initiator` | `string` | Address creating the payment |
| `paymentId` | `string` | Unique payment identifier |
| `merchantAddress` | `string` | Merchant to receive funds |
| `tokenAddress` | `string` | SAC token address |
| `amount` | `bigint` | Amount in stroops |
| `signers` | `string[]` | Authorised signer addresses (no duplicates) |
| `requiredSignatures` | `number` | Minimum signatures to execute |

```typescript
await client.initiateMultisigPayment(
  initiatorAddress,
  'MS-001',
  merchantAddress,
  tokenAddress,
  50_000_000n,
  [signer1, signer2, signer3],
  2, // 2-of-3
);
```

#### `signMultisigPayment(signer: string, paymentId: string, signature: Buffer): Promise<void>`

Add a signature to a pending multisig payment.

```typescript
await client.signMultisigPayment(signer1Address, 'MS-001', signatureBuffer);
```

#### `executeMultisigPayment(payer: string, paymentId: string): Promise<void>`

Execute a multisig payment once the signature threshold is met.

```typescript
await client.executeMultisigPayment(payerAddress, 'MS-001');
```

---

### Payment Requests

#### `createPaymentRequest(merchant, requestId, token, amount, memo, ttl): Promise<void>`

Create a time-limited payment request that a payer can fulfil.

| Parameter | Type | Description |
|---|---|---|
| `merchant` | `string` | Merchant address |
| `requestId` | `string` | Unique request identifier |
| `token` | `string` | SAC token address |
| `amount` | `bigint` | Amount in stroops |
| `memo` | `string` | Payment memo |
| `ttl` | `bigint` | Time-to-live in seconds |

```typescript
await client.createPaymentRequest(
  merchantAddress,
  'REQ-001',
  tokenAddress,
  25_000_000n,
  'Invoice #42',
  86400n, // 24 hours
);
```

#### `payPaymentRequest(payer: string, requestId: string): Promise<void>`

Fulfil a payment request.

```typescript
await client.payPaymentRequest(payerAddress, 'REQ-001');
```

#### `cancelPaymentRequest(caller: string, requestId: string): Promise<void>`

Cancel an unexpired payment request before it has been paid. Only the merchant who created the request may call this.

| Parameter | Type | Description |
|---|---|---|
| `caller` | `string` | Address of the merchant cancelling the request |
| `requestId` | `string` | Unique ID of the payment request to cancel |

**Caller validation:** If `walletAddress` is configured on the client (via `ClientConfig.walletAddress` or `client.setWalletAddress()`), the supplied `caller` must match exactly. A mismatch throws `LumenFlowError` with code `Unauthorized` *before* any RPC call is made, saving a round-trip.

```typescript
// Option 1 — pass walletAddress at construction time
const client = new LumenFlowClient({
  contractId,
  rpcUrl,
  networkPassphrase: Networks.TESTNET,
  walletAddress: merchantKeypair.publicKey(), // enables pre-flight check
});
client.setSigner(tx => { tx.sign(merchantKeypair); return tx; });

await client.cancelPaymentRequest(merchantKeypair.publicKey(), 'REQ-001');

// Option 2 — set wallet address after construction (e.g. after wallet connects)
client.setWalletAddress(merchantAddress);
await client.cancelPaymentRequest(merchantAddress, 'REQ-002');
```

**Error thrown on caller mismatch:**

```typescript
try {
  // walletAddress = 'GCEZ…', caller = 'GBZX…'
  await client.cancelPaymentRequest(differentAddress, 'REQ-003');
} catch (err) {
  if (err instanceof LumenFlowError && err.code === PaymentErrorCode.Unauthorized) {
    console.error('Caller does not match the connected wallet');
  }
}
```

---

### Subscriptions

#### `createSubscriptionPlan(merchant, planId, token, amount, intervalSecs, maxCycles): Promise<void>`

Create a recurring payment plan (merchant only).

```typescript
await client.createSubscriptionPlan(
  merchantAddress,
  'PLAN-MONTHLY',
  tokenAddress,
  10_000_000n,
  2_592_000n, // 30 days
  12,         // up to 12 charges
);
```

#### `subscribe(subscriber, subscriptionId, planId): Promise<void>`

Subscribe to a plan.

```typescript
await client.subscribe(subscriberAddress, 'SUB-001', 'PLAN-MONTHLY');
```

#### `chargeSubscription(subscriptionId: string): Promise<void>`

Trigger a charge cycle for a subscription (callable by anyone when the interval has elapsed).

```typescript
await client.chargeSubscription('SUB-001');
```

#### `cancelSubscription(subscriber: string, subscriptionId: string): Promise<void>`

Cancel an active subscription.

```typescript
await client.cancelSubscription(subscriberAddress, 'SUB-001');
```

---

### Utility: `signPaymentPayload`

Helper to build and sign the ed25519 payload expected by `processPaymentWithSignature`.

```typescript
import { signPaymentPayload } from '@lumenflow/sdk';
import { Keypair } from '@stellar/stellar-sdk';

const keypair = Keypair.fromSecret('S...');
const { signature, publicKey } = signPaymentPayload(
  keypair,
  orderId,
  merchantAddress,
  tokenAddress,
  amount,
);
```

---

### Utility: `verifyWebhookSignature`

Verify the HMAC-SHA256 signature of an incoming webhook payload using constant-time
comparison to prevent timing attacks.

```typescript
import { verifyWebhookSignature } from '@lumenflow/sdk';

// In your webhook handler (e.g. Express):
app.post('/webhooks/lumenflow', (req, res) => {
  const rawBody = req.rawBody; // Buffer, not parsed JSON
  const signature = req.headers['x-lumenflow-signature'] as string;
  const secret = process.env.LUMENFLOW_WEBHOOK_SECRET!;

  const valid = verifyWebhookSignature(rawBody, signature, secret);
  if (!valid) {
    return res.status(401).send('Invalid signature');
  }

  // Process the verified event...
});
```

**Throws** on malformed inputs (null payload, empty signature, or empty secret).
Returns `true` for valid signatures, `false` for invalid.

| Parameter | Type | Description |
|---|---|---|
| `payload` | `Buffer \| string` | Raw webhook body |
| `signature` | `string` | Hex-encoded HMAC-SHA256 digest from the webhook header |
| `secret` | `string` | Shared secret used to compute the expected HMAC |

---

### Utility: `client.getWebhookDeliveryStatus`

Check whether a webhook event has been delivered, without opening the dashboard.
Useful for reconciliation jobs and for confirming delivery after a payment.

```typescript
const status = await client.getWebhookDeliveryStatus('evt_01HXYZ...');

if (status === null) {
  console.log('Unknown event ID');
} else if (status.delivered) {
  console.log(`Delivered after ${status.attempts} attempt(s) at ${status.lastAttemptAt}`);
} else {
  console.log(`Not yet delivered — ${status.attempts} attempt(s), last at ${status.lastAttemptAt}`);
}
```

**Returns:** `WebhookDeliveryStatus | null` — `null` when the event ID is unknown.

```typescript
interface WebhookDeliveryStatus {
  delivered: boolean;     // true once the endpoint acknowledged the event
  attempts: number;       // number of delivery attempts made so far
  lastAttemptAt: string;  // ISO-8601 timestamp of the most recent attempt
}
```

| Parameter | Type | Description |
|---|---|---|
| `eventId` | `string` | Webhook event ID (as sent in the `x-lumenflow-event-id` header) |

---

## Types

### `Merchant`

```typescript
interface Merchant {
  address: string;
  name: string;
  description: string;
  contactInfo: string;
  category: MerchantCategory;
  active: boolean;
  verified: boolean;
  registeredAt: bigint;
  totalReceived: bigint;
  payoutAddress?: string;  // optional settlement override set via setPayoutAddress
}
```

### `PaymentOrder`

```typescript
interface PaymentOrder {
  orderId: string;
  merchantAddress: string;
  payer: string;
  token: string;
  amount: bigint;
  status: PaymentStatus;   // Completed | PartiallyRefunded | FullyRefunded
  paidAt: bigint;          // Unix timestamp
  refundedAmount: bigint;
  memo: string;
  tags?: string[];
  note?: string;
  externalId?: string;     // optional external order ID, indexed for getPaymentByExternalId
}
```

### `PaymentSummary`

```typescript
interface PaymentSummary {
  orderId: string;
  merchantAddress: string;
  amount: bigint;
  token: string;
  status: PaymentStatus;
  paidAt: bigint;
}
```

### `PaymentPage`

```typescript
interface PaymentPage {
  payments: PaymentOrder[];
  nextCursor?: string;  // null when no more pages
  total: number;        // total matching records before limit
}
```

### `PaymentFilter`

```typescript
interface PaymentFilter {
  dateStart?: bigint;   // Unix timestamp
  dateEnd?: bigint;
  amountMin?: bigint;
  amountMax?: bigint;
  token?: string;
  status: StatusFilter; // Any | Completed | PartiallyRefunded | FullyRefunded
  tag?: string;
}
```

### `RefundRecord`

```typescript
interface RefundRecord {
  refundId: string;
  orderId: string;
  initiator: string;
  amount: bigint;
  reason: string;
  status: RefundStatus; // Pending | Approved | Rejected | Completed | Disputed
  createdAt: bigint;
}
```

### `MultisigPayment`

```typescript
interface MultisigPayment {
  paymentId: string;
  merchantAddress: string;
  token: string;
  amount: bigint;
  requiredSignatures: number;
  signers: string[];
  signatures: Buffer[];
  signedBy: string[];
  executed: boolean;
  createdAt: bigint;
}
```

### `GlobalStats`

```typescript
interface GlobalStats {
  totalPayments: number;
  totalVolume: bigint;
  totalRefunds: number;
  totalRefundVolume: bigint;
  activeMerchants: number;
}
```

---

## Installation

```bash
npm install @lumenflow/sdk
```

## Development

To build the SDK from source:

```bash
cd sdk
npm install
npm run build
npm test
```

## Migrating between versions

Minor releases of `@lumenflow/sdk` may contain **breaking API changes**. A migration
is required whenever you upgrade across a minor version boundary that is marked as
breaking in the [`CHANGELOG.md`](CHANGELOG.md) — for example, when a method
signature changes, a type is renamed, or a return shape is altered.

Before upgrading:

1. Read the [`CHANGELOG.md`](CHANGELOG.md) entry for the target version.
2. Follow the matching versioned migration section in the
   [Upgrade Guide](../docs/upgrade-guide.md), which provides step-by-step
   instructions and before/after code samples for every breaking change.
3. Run your test suite against the new version.

If the release notes do not mention any breaking changes, the upgrade is
drop-in and no migration steps are needed.

## Version and RPC diagnostics

The installed SDK version is available as `VERSION` for diagnostics and User-Agent metadata:

```typescript
import { LumenFlowClient, VERSION } from '@lumenflow/sdk';

console.log(VERSION);
const client = new LumenFlowClient({
  contractId: 'C...',
  rpcUrl: 'https://rpc.example',
  networkPassphrase: 'Test SDF Network ; September 2015',
});
```

RPC calls made by `LumenFlowClient` include the same value in the `X-SDK-Version` header.

## Error Handling

Contract errors surface as `LumenFlowError` with a typed `code` property:

```typescript
import { LumenFlowError, PaymentErrorCode } from '@lumenflow/sdk';

try {
  await client.processPaymentWithNonce(/* ... */);
} catch (err) {
  if (err instanceof LumenFlowError) {
    switch (err.code) {
      case PaymentErrorCode.InvalidNonce:
        console.error('Nonce mismatch — fetch current nonce and increment by 1');
        break;
      case PaymentErrorCode.OrderAlreadyExists:
        console.error('Duplicate order ID');
        break;
      default:
        console.error(`Contract error ${err.code}: ${err.message}`);
    }
  }
}
```

See [`src/errors.ts`](src/errors.ts) for the full list of error codes.

### Error shape and serialization

Every `LumenFlowError` exposes:

| Member | Description |
|---|---|
| `code` | Numeric `PaymentErrorCode`. Unknown codes are preserved as-is. |
| `codeName` | Enum name (e.g. `"InvalidSignature"`), or `"Unknown"`. |
| `message` | Catalogue message for the code, or an "unknown error" fallback. |
| `messageKey` | Localization key (e.g. `"error.invalidsignature"`, `"error.unknown"`). |
| `details` | Optional extra context (the raw RPC message, an object, etc.). |
| `toJSON()` | Plain, JSON-safe object — used automatically by `JSON.stringify`. |

Because `LumenFlowError` implements `toJSON()`, it survives being logged or sent
across a process / network boundary (a bare `Error` would `JSON.stringify` to
`{}`):

```typescript
JSON.stringify(err);
// {"name":"LumenFlowError","code":23,"codeName":"InvalidSignature",
//  "message":"The provided signature is invalid or does not match the public key.",
//  "messageKey":"error.invalidsignature"}
```

Raw contract / RPC failures are normalized to a `LumenFlowError` internally
(`normalizeContractError`): a recognised numeric `code` maps to its
`PaymentErrorCode`; anything else becomes `PaymentErrorCode.InvalidInput` with the
original text kept in `details`.

---

## Rate Limiting

The LumenFlow SDK communicates with Stellar Horizon and Soroban RPC endpoints. Both are subject to rate limits. The SDF public Horizon instance allows **3 600 requests per hour per IP** in standard REST mode, and up to **100 events/second** on Server-Sent Events streaming connections.

When a limit is exceeded Horizon responds with **HTTP 429 Too Many Requests** and a `Retry-After` header indicating how many seconds to wait before retrying.

### Built-in retry logic

The SDK includes a production-ready exponential backoff helper in [`src/retry.ts`](src/retry.ts) that is applied automatically to all RPC read operations performed through `LumenFlowClient`. The default policy retries up to **3 attempts** with a base delay of **200 ms**, capped at **5 000 ms**, and **20% jitter** to avoid thundering-herd behaviour.

### HTTP 429 — Rate Limit Handling

When a **429 Too Many Requests** response is received the retry helper:

1. **Reads the `Retry-After` header** — if present and valid (a positive integer number of seconds), the SDK waits exactly that duration before the next attempt.
2. **Falls back to exponential back-off** — if `Retry-After` is absent, zero, or non-numeric, standard exponential back-off with jitter is used instead.
3. **Respects the configured retry limit** — regardless of the `Retry-After` value, the retry count is never exceeded.

```typescript
import { withRetry, getRetryAfterMs } from '@lumenflow/sdk/retry';

// The helper automatically handles Retry-After:
const result = await withRetry(
  () => sorobanRpcCall(),
  { maxRetries: 3, baseDelayMs: 200, maxDelayMs: 5000 }
);

// You can also inspect the Retry-After value yourself:
const delayMs = getRetryAfterMs(error); // returns null if not a 429 or no header
```

The `RetryExhaustedError` class is thrown when all retry attempts fail, and includes `retryCount` and `lastError` properties for observability:

```typescript
import { withRetry, RetryExhaustedError } from '@lumenflow/sdk/retry';

try {
  await withRetry(() => rpcCall(), { maxRetries: 2 });
} catch (err) {
  if (err instanceof RetryExhaustedError) {
    console.error(`Failed after ${err.retryCount} retries:`, err.lastError);
  }
}
```

### Contract event validation

`fetchContractEvents` validates every event against the SDK event catalog before returning it. Malformed events are discarded and logged with `console.warn` by default. Set `strict: true` in the poller options to throw an `EventCompatError` instead:

```ts
const events = await fetchContractEvents({
  rpcUrl,
  contractId,
  strict: true,
});
```

The same validation is applied before `pollContractEvents` invokes its callback, so invalid RPC payloads never reach application code.

You can override the retry policy per call:

```typescript
const merchant = await client.getMerchant(address, {
  maxAttempts: 5,
  baseDelayMs: 500,
  maxDelayMs: 15_000,
  jitter: 0.3,
});
```

The `withRetry` helper can also be used directly for custom Horizon queries:

```typescript
import { withRetry } from '@lumenflow/sdk/retry';

const stats = await withRetry(
  () => fetch('https://horizon-testnet.stellar.org/fee_stats').then(r => r.json()),
  { maxAttempts: 4, baseDelayMs: 300 }
);
```

Errors that are automatically retried: `TypeError` (network failure), HTTP 408, 429, 500, 502, 503, 504. `LumenFlowError` contract errors are **not** retried and propagate immediately.

For full documentation on Horizon rate limits, `Retry-After` header handling, and a standalone exponential backoff implementation, see **[docs/api-rate-limits.md](../docs/api-rate-limits.md)**.

## Development

```bash
# Build
npm run build

# Test
npm test
```

---

## Real-Time Payment Notifications

`subscribeToPayments` opens a Horizon [Server-Sent Events](https://developers.stellar.org/docs/data/horizon/api-reference/resources/operations/object/payment) (SSE) stream for a merchant address and delivers strongly-typed `PaymentEvent` objects to a callback in real time.

- Lower latency than HTTP polling
- Automatic reconnection after 30 seconds of inactivity
- Cleanly closable via `unsubscribe()`

### Basic usage

```typescript
import { subscribeToPayments } from '@lumenflow/sdk';

const subscription = subscribeToPayments(
  'GABC...merchantAddress',           // Stellar merchant account
  (event) => {
    console.log('Payment received!');
    console.log('  From:    ', event.payer);
    console.log('  Amount:  ', event.amount.toString(), 'stroops');
    console.log('  Token:   ', event.token);
    console.log('  Order ID:', event.order_id);
  },
  {
    horizonUrl: 'https://horizon-testnet.stellar.org', // default: testnet
  },
);

// When you no longer need the subscription:
subscription.unsubscribe();
```

### Options

| Option | Type | Default | Description |
|---|---|---|---|
| `horizonUrl` | `string` | testnet URL | Horizon base URL |
| `inactivityTimeoutMs` | `number` | `30_000` | Reconnect after N ms of silence |
| `eventSourceFactory` | `EventSourceFactory` | Global `EventSource` | Override in tests or custom environments |

### PaymentEvent shape

```typescript
interface PaymentEvent {
  type: string;             // e.g. "payment"
  order_id: string;         // Horizon operation ID
  merchant_address: string; // "to" address
  payer: string;            // "from" address
  token: string;            // asset code or "native"
  amount: bigint;           // in stroops (1 XLM = 10_000_000 stroops)
  timestamp: bigint;        // Unix seconds
  raw: Record<string, unknown>; // full Horizon payload
}
```

### Testnet vs mainnet

```typescript
// Testnet
const sub = subscribeToPayments(merchant, callback, {
  horizonUrl: 'https://horizon-testnet.stellar.org',
});

// Mainnet
const sub = subscribeToPayments(merchant, callback, {
  horizonUrl: 'https://horizon.stellar.org',
});
```

## Address Validation

For frontend applications, the SDK provides utilities to validate Stellar addresses:

```typescript
import { isValidStellarAddress, isValidStellarContractId } from '@lumenflow/sdk';

// Validate a Stellar public key (G-address)
const isValid = isValidStellarAddress('GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
console.log(isValid); // true

// Validate a Stellar contract ID (C-address)
const isContractValid = isValidStellarContractId('CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
console.log(isContractValid); // true
```

### Validation Rules

- **Stellar Public Keys (G-address)**: Must start with 'G', be exactly 56 characters, and use valid base32 encoding
- **Stellar Contract IDs (C-address)**: Must start with 'C', be exactly 56 characters, and use valid base32 encoding

**Note**: The validation functions perform lightweight format checking. For production use with full checksum validation, consider using `@stellar/stellar-sdk`'s `StrKey` utilities:

```typescript
import { StrKey } from '@stellar/stellar-sdk';

try {
  StrKey.decodeEd25519PublicKey(address);
  // Valid address
} catch {
  // Invalid address
}
```

## Retry Configuration

The SDK provides automatic retry logic for transient HTTP errors (429, 503, 504, network failures) when using the `Client` class.

### Default Retry Configuration

```typescript
import { DEFAULT_RETRY_CONFIG } from '@lumenflow/sdk';

console.log(DEFAULT_RETRY_CONFIG);
// {
//   maxAttempts: 5,
//   initialDelayMs: 100,
//   maxDelayMs: 10000,
//   backoffMultiplier: 2,
//   jitterFactor: 0.1,
//   retryableStatusCodes: [429, 503, 504],
// }
```

### Using the Client with Custom Retry Config

```typescript
import { Client, ClientConfig } from '@lumenflow/sdk';

const config: ClientConfig = {
  rpcUrl: 'https://soroban-testnet.stellar.org',
  contractId: 'your-contract-id',
  retryConfig: {
    maxAttempts: 10,           // Increase max attempts
    initialDelayMs: 200,       // Start with longer delay
    maxDelayMs: 30000,          // Allow longer max delay
  },
};

const client = new Client(config);
```

### Retry Behavior

- **Transient errors** (429, 503, 504, network failures) are automatically retried with exponential backoff and jitter
- **Business logic errors** (`LumenFlowError`) are not retried and propagate immediately
- **Non-retryable HTTP errors** (400, 401, 403, etc.) are not retried

### Manual Retry

You can also use the `withRetry` utility directly:

```typescript
import { withRetry, RetryConfig } from '@lumenflow/sdk';

const config: Partial<RetryConfig> = {
  maxAttempts: 3,
  initialDelayMs: 100,
};

await withRetry(async () => {
  // Your async operation here
  await someApiCall();
}, config);
```

---

## Browser and Environment Compatibility

### Lazy-loaded contract wrapper

The contract wrapper (which pulls in the Stellar SDK XDR types) is **not** loaded
at import time. It is fetched dynamically via `import()` on the first RPC call
made through `LumenFlowClient`, which keeps the initial bundle small for browser
consumers. No configuration is required — the first call simply resolves the
wrapper before proceeding.

```typescript
import { LumenFlowClient } from '@lumenflow/sdk'; // no XDR code loaded yet

const client = new LumenFlowClient({ contractId, rpcUrl, networkPassphrase });

// The contract wrapper is loaded here, on the first RPC call:
const merchant = await client.getMerchant(address);
```

If you need to warm the wrapper ahead of time (e.g. to avoid a delay on the first
user interaction), make any read call during app initialisation.

### Supported Browsers

The `@lumenflow/sdk` uses the [WebCrypto API](https://developer.mozilla.org/en-US/docs/Web/API/Web_Crypto_API) and standard ES2020 features. The following browser versions are officially supported and tested in CI:

| Browser | Minimum Version | Notes |
|---------|----------------|-------|
| Chrome  | 90             | Full support |
| Firefox | 89             | Full support |
| Safari  | 15             | Full support (WebCrypto available since 15) |
| Edge    | 90             | Full support (Chromium-based) |

> **Note:** Safari versions below 15 have incomplete WebCrypto support and are **not** supported. Users on older Safari should upgrade their browser.

### Supported Node.js Versions

| Node.js | Support |
|---------|---------|
| 18.x (LTS) | ✅ Minimum supported version |
| 20.x (LTS) | ✅ Fully supported |
| 22.x (LTS) | ✅ Fully supported |

Node.js 16.x and below are **not** supported.

### Required Polyfills

In environments that do not natively support the following APIs, you must include polyfills before importing the SDK:

| API | Required In | Recommended Polyfill |
|-----|------------|----------------------|
| `globalThis` | IE, older Safari | [globalthis](https://www.npmjs.com/package/globalthis) |
| `TextEncoder` / `TextDecoder` | Node.js < 18, IE | [text-encoding](https://www.npmjs.com/package/text-encoding) |
| `WebCrypto` (`crypto.subtle`) | Node.js < 15, Safari < 15 | Use Node.js 18+ built-in or a server-side crypto library |

Example — polyfilling `TextEncoder` in a legacy environment:

```typescript
import 'text-encoding'; // must come before SDK import
import { LumenFlowClient } from '@lumenflow/sdk';
```

### Unsupported Environment Detection

The SDK checks for required runtime APIs at initialisation time. If a required API is missing, it throws a descriptive error immediately rather than failing silently at call time:

```
LumenFlowInitError: The WebCrypto API (crypto.subtle) is not available in this
environment. Upgrade to a supported browser (Chrome 90+, Firefox 89+, Safari 15+,
Edge 90+) or Node.js 18+.
```

This ensures integrators catch configuration problems early in development rather than encountering cryptic errors at runtime.

### CI Browser Matrix

Browser compatibility is continuously validated by the `.github/workflows/compat-matrix.yml` workflow, which runs on every pull request and weekly on Mondays. The matrix tests the SDK against all documented Node.js versions and documented minimum browser targets via Playwright.

---

## Refund Recovery

When a client-driven refund is interrupted mid-flow (network loss, process crash, etc.) the on-chain refund can be left in an intermediate state. The `RefundRecovery` utilities let merchants identify and re-attempt those stuck refunds.

### Quick start

```typescript
import {
  recoverRefund,
  RefundRecoveryError,
  RetryExhaustedError,
  type RefundOps,
} from '@lumenflow/sdk';

// Wire up contract operations via your LumenFlowClient.
const ops: RefundOps = {
  getRefund:      (id)    => client.getRefund(id),
  initiateRefund: (p)     => client.initiateRefund(p),
  approveRefund:  (c, id) => client.approveRefund(c, id),
  executeRefund:  (id)    => client.executeRefund(id),
};

const result = await recoverRefund(ops, {
  refundId: 'REFUND_001',
  orderId:  'ORDER_001',
  amount:   BigInt(5_000_000),
  reason:   'duplicate charge',
  caller:   merchantKeypair.publicKey(),
});

console.log(result.finalStatus);   // 'Completed'
console.log(result.stepsApplied);  // e.g. ['approve', 'execute']
```

### Finding stuck pending refunds

Use `findStuckRefunds` to discover refunds stuck in `Pending` state beyond a configurable age threshold. The helper returns only refunds that are older than `thresholdMs` milliseconds and still in `Pending` status.

```typescript
import { findStuckRefunds } from '@lumenflow/sdk';

const stuck = await findStuckRefunds({
  // Fetch a page of refunds from your data source.
  listRefunds: (cursor) => client.getRefunds({ cursor, limit: 50 }),
  // Treat refunds older than 1 hour as stuck.
  thresholdMs: 60 * 60 * 1000,
});

for (const refund of stuck) {
  console.log(`Stuck refund: ${refund.id} (created ${refund.createdAt})`);
}
```

### Retrying a stuck refund

Once you have identified stuck refunds, pass each one to `recoverRefund`:

```typescript
import { recoverRefund, RefundRecoveryError, RetryExhaustedError } from '@lumenflow/sdk';

for (const refund of stuck) {
  try {
    const result = await recoverRefund(ops, {
      refundId: refund.id,
      orderId:  refund.orderId,
      amount:   refund.amount,
      reason:   refund.reason,
      caller:   merchantKeypair.publicKey(),
      // Drive all the way through to Completed.
      targetPhase: 'executed',
      // Retry each step up to 3 times on transient errors.
      maxRetriesPerStep: 3,
      backoff: { baseDelayMs: 1000, maxDelayMs: 30_000, jitter: true },
    });
    console.log(`Recovered ${refund.id}: ${result.finalStatus}`);
  } catch (err) {
    if (err instanceof RefundRecoveryError) {
      // Rejected or Disputed — requires human review.
      console.error(`Manual action needed for ${refund.id}: ${err.message}`);
    } else if (err instanceof RetryExhaustedError) {
      // All retries exhausted — log and alert.
      console.error(`Retry limit hit for step '${err.step}' on ${refund.id}`);
    } else {
      throw err;
    }
  }
}
```

### Partial recovery

To drive the refund only to a specific phase (e.g. `approved` but not yet `executed`), set `targetPhase`:

```typescript
await recoverRefund(ops, {
  refundId: 'REFUND_001',
  orderId:  'ORDER_001',
  amount:   BigInt(5_000_000),
  reason:   'duplicate charge',
  caller:   merchantKeypair.publicKey(),
  targetPhase: 'approved', // stop after approval, before execution
});
```

### API reference

| Export | Description |
|--------|-------------|
| `recoverRefund(ops, params)` | Reconciles and resumes an interrupted refund. Safe to call repeatedly and on already-completed refunds. |
| `findStuckRefunds(options)` | Returns refunds in `Pending` state older than the configured threshold. |
| `RefundRecoveryError` | Thrown when the refund is `Rejected`/`Disputed` or cannot converge. |
| `RetryExhaustedError` | Thrown when all per-step retry attempts are exhausted. |
| `computeBackoffDelay` | Utility for computing exponential backoff delay with optional jitter. |
| `defaultIsTransient` | Default heuristic: `LumenFlowError` is permanent; network/timeout errors are transient. |

See `sdk/src/refundRecovery.ts` for full type definitions and `sdk/src/tests/refundRecovery.test.ts` for usage examples.
