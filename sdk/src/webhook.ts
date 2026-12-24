import { createHmac, timingSafeEqual } from "crypto";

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