import { createHmac, timingSafeEqual } from "crypto";
import { encryptField, isPiiField } from "./security/dataEncryption";
import { minimizeFields } from "./security/fieldMinimization";

const SIGNATURE_PATTERN = /^sha256=([a-f0-9]*)$/i;

export const WEBHOOK_EVENT_TYPES = [
  "payment_created",
  "payment_completed",
  "payment_failed",
  "merchant_limit_approaching",
] as const;

export type WebhookEventType = (typeof WEBHOOK_EVENT_TYPES)[number];

export interface MerchantLimitApproachingPayload {
  merchantId: string;
  limitType: "max_payment_amount" | "rate_limit_quota";
  limit: string;
  currentUsage: string;
  usagePercentage: number;
  thresholdPercentage: number;
  periodStart?: string;
  periodEnd?: string;
}

export interface WebhookEvent<T = unknown> {
  id: string;
  type: WebhookEventType;
  createdAt: string;
  data: T;
}

export type MerchantLimitApproachingEvent = WebhookEvent<MerchantLimitApproachingPayload>;

export function isWebhookEventType(value: string): value is WebhookEventType {
  return (WEBHOOK_EVENT_TYPES as readonly string[]).includes(value);
}

export function isMerchantLimitApproachingEvent(
  event: WebhookEvent,
): event is MerchantLimitApproachingEvent {
  return event.type === "merchant_limit_approaching";
}

export function verifyWebhookSignature(
  payload: Buffer,
  signature: string,
  secret: string,
): boolean {
  if (!secret) {
    throw new Error("Webhook secret must not be empty");
  }

  const match = SIGNATURE_PATTERN.exec(signature);
  if (!match) {
    throw new Error("Webhook signature must use the format sha256=<64 hex characters>");
  }

  const expected = createHmac("sha256", secret).update(payload).digest();
  const received = Buffer.from(match[1], "hex");
  if (received.length !== expected.length) {
    return false;
  }

  return timingSafeEqual(expected, received);
}

export interface WebhookPayloadOptions {
  eventType: string;
  payload: Record<string, unknown>;
  merchantPublicKey: string;
}

export interface EncryptedWebhookPayload {
  eventType: string;
  payload: Record<string, unknown>;
  encryptedFields: string[];
}

/**
 * Builds a webhook payload ready for delivery to a merchant endpoint.
 *
 * 1. Applies field minimization for the given event type, removing fields
 *    that are not relevant to that event.
 * 2. Encrypts any remaining PII fields (e.g. payer address, memo) with the
 *    merchant's public key so they are never delivered in plaintext.
 * 3. Leaves non-PII fields untouched as plaintext.
 */
export function buildWebhookPayload({
  eventType,
  payload,
  merchantPublicKey,
}: WebhookPayloadOptions): EncryptedWebhookPayload {
  if (!eventType) {
    throw new Error("Webhook event type must not be empty");
  }
  if (!merchantPublicKey) {
    throw new Error("Merchant public key must not be empty");
  }

  const minimized = minimizeFields(eventType, payload);
  const encryptedFields: string[] = [];
  const result: Record<string, unknown> = {};

  for (const [key, value] of Object.entries(minimized)) {
    if (value === undefined || value === null) {
      result[key] = value;
      continue;
    }

    if (isPiiField(key)) {
      result[key] = encryptField(String(value), merchantPublicKey);
      encryptedFields.push(key);
    } else {
      result[key] = value;
    }
  }

  return {
    eventType,
    payload: result,
    encryptedFields,
  };
}

/**
 * Serializes a built webhook payload to a JSON string for delivery.
 */
export function serializeWebhookPayload(
  built: EncryptedWebhookPayload,
): string {
  return JSON.stringify(built);
}

export function verifyWebhookDelivery(
  payload: Buffer,
  signature: string,
  secret: string,
): WebhookEvent {
  if (!verifyWebhookSignature(payload, signature, secret)) {
    throw new Error("Invalid webhook signature");
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(payload.toString("utf8"));
  } catch {
    throw new Error("Webhook payload must be valid JSON");
  }

  if (
    typeof parsed !== "object" ||
    parsed === null ||
    typeof (parsed as { type?: unknown }).type !== "string"
  ) {
    throw new Error("Webhook payload must be an object with a string type");
  }

  const event = parsed as WebhookEvent;
  if (!isWebhookEventType(event.type)) {
    throw new Error(`Unsupported webhook event type: ${event.type}`);
  }

  return event;
}