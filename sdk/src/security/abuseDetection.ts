/**
 * Abuse detection for payment link and webhook endpoints (issue #899).
 *
 * Tracks per-source request behaviour and flags patterns that indicate
 * scraping, card-testing or webhook flooding:
 *   - high request volume in a short burst window
 *   - a high ratio of failed / rejected responses (card testing, probing)
 *   - repeated hits against many distinct payment links from one source
 *
 * The detector is advisory: it returns a verdict and a reason so the caller
 * decides whether to challenge, throttle or block.
 */

export type AbuseSeverity = "ok" | "suspicious" | "abusive";

export interface AbuseVerdict {
  severity: AbuseSeverity;
  /** Human-readable explanation, empty when `ok`. */
  reason: string;
}

export interface AbuseDetectorOptions {
  /** Burst window in ms over which requests are counted. Default: 10_000. */
  windowMs?: number;
  /** Requests within the window that mark a source `suspicious`. Default: 30. */
  suspiciousCount?: number;
  /** Requests within the window that mark a source `abusive`. Default: 60. */
  abusiveCount?: number;
  /**
   * Failure ratio (0..1) that marks a source `abusive` once it has made at
   * least `minSampleForRatio` requests. Default: 0.7.
   */
  failureRatio?: number;
  /** Minimum requests before the failure ratio is evaluated. Default: 10. */
  minSampleForRatio?: number;
  /** Distinct target resources in the window that mark a source `abusive`. Default: 20. */
  distinctTargets?: number;
  /** Injectable clock for testing. Default: `Date.now`. */
  now?: () => number;
}

export interface RequestSample {
  /** Stable identifier for the caller (IP, API key, wallet). */
  source: string;
  /** Payment-link id or webhook endpoint id being hit. */
  target: string;
  /** Whether the request was rejected (4xx/5xx, bad signature, declined). */
  failed: boolean;
}

interface Window {
  start: number;
  total: number;
  failed: number;
  targets: Set<string>;
}

export class AbuseDetector {
  private readonly opts: Required<Omit<AbuseDetectorOptions, "now">>;
  private readonly now: () => number;
  private readonly windows = new Map<string, Window>();

  constructor(options: AbuseDetectorOptions = {}) {
    this.now = options.now ?? Date.now;
    this.opts = {
      windowMs: options.windowMs ?? 10_000,
      suspiciousCount: options.suspiciousCount ?? 30,
      abusiveCount: options.abusiveCount ?? 60,
      failureRatio: options.failureRatio ?? 0.7,
      minSampleForRatio: options.minSampleForRatio ?? 10,
      distinctTargets: options.distinctTargets ?? 20,
    };
  }

  /** Record a request and return the current verdict for its source. */
  record(sample: RequestSample): AbuseVerdict {
    const t = this.now();
    let w = this.windows.get(sample.source);
    if (!w || t - w.start >= this.opts.windowMs) {
      w = { start: t, total: 0, failed: 0, targets: new Set() };
      this.windows.set(sample.source, w);
    }
    w.total += 1;
    if (sample.failed) w.failed += 1;
    w.targets.add(sample.target);

    return this.evaluate(w);
  }

  /** Current verdict for a source without recording a new request. */
  verdict(source: string): AbuseVerdict {
    const w = this.windows.get(source);
    if (!w || this.now() - w.start >= this.opts.windowMs) {
      return { severity: "ok", reason: "" };
    }
    return this.evaluate(w);
  }

  private evaluate(w: Window): AbuseVerdict {
    const o = this.opts;
    if (w.total >= o.abusiveCount) {
      return {
        severity: "abusive",
        reason: `${w.total} requests in ${o.windowMs}ms burst window`,
      };
    }
    if (w.targets.size >= o.distinctTargets) {
      return {
        severity: "abusive",
        reason: `${w.targets.size} distinct targets hit from one source`,
      };
    }
    if (
      w.total >= o.minSampleForRatio &&
      w.failed / w.total >= o.failureRatio
    ) {
      return {
        severity: "abusive",
        reason: `${Math.round((w.failed / w.total) * 100)}% failure rate over ${w.total} requests`,
      };
    }
    if (w.total >= o.suspiciousCount) {
      return {
        severity: "suspicious",
        reason: `${w.total} requests in ${o.windowMs}ms burst window`,
      };
    }
    return { severity: "ok", reason: "" };
  }

  /** Forget the tracked window for a source. */
  reset(source: string): void {
    this.windows.delete(source);
  }
}

/* -------------------------------------------------------------------------- */
/* Payment velocity abuse detection (issue #1645)                             */
/* -------------------------------------------------------------------------- */

/** Sliding window for per-payer payment velocity. Default: 5 minutes. */
export const PAYMENT_VELOCITY_WINDOW_MS = 300_000;
/** Maximum payments a single payer may submit within the velocity window. */
export const PAYMENT_VELOCITY_MAX_PAYMENTS = 20;
/** Sliding window for per-merchant refund ratio. Default: 24 hours. */
export const REFUND_RATE_WINDOW_MS = 86_400_000;
/** Refund ratio (0..1) above which a merchant is flagged for review. */
export const REFUND_RATE_THRESHOLD = 0.9;
/** Maximum payment-to-refund latency that counts as a round trip. */
export const ROUND_TRIP_WINDOW_MS = 60_000;

export type SuspiciousActivityReasonCode =
  | "PAYMENT_VELOCITY_EXCEEDED"
  | "HIGH_REFUND_RATE"
  | "RAPID_PAYMENT_REFUND_ROUND_TRIP";

export interface SuspiciousActivityEvent {
  reasonCode: SuspiciousActivityReasonCode;
  /** Account (or payer) the activity is attributed to. */
  account: string;
  /** Merchant involved in the activity, when applicable. */
  merchant?: string;
  /** Payer involved in the activity, when applicable. */
  payer?: string;
  /** Payment amount in minor units, when applicable. */
  amount?: number;
  /** Timestamp (ms since epoch) at which the activity was detected. */
  timestamp: number;
  /** Human-readable explanation of the rule that fired. */
  details: string;
}

export interface PaymentRecord {
  /** Unique payment identifier, used to correlate refunds. */
  paymentId: string;
  payer: string;
  merchant: string;
  amount: number;
  /** Timestamp of the payment. Defaults to the detector clock. */
  timestamp?: number;
}

export interface RefundRecord {
  /** Payment identifier the refund refers to. */
  paymentId: string;
  payer?: string;
  merchant: string;
  amount?: number;
  /** Timestamp of the refund. Defaults to the detector clock. */
  timestamp?: number;
}

export interface PaymentAbuseDetectorOptions {
  /** Injectable clock for testing. Default: `Date.now`. */
  now?: () => number;
  /** Minimum payments in the refund window before the ratio is evaluated. Default: 10. */
  minSampleForRefundRatio?: number;
  /** Callback invoked whenever a suspicious activity event is emitted. */
  onSuspiciousActivity?: (event: SuspiciousActivityEvent) => void;
}

interface MerchantWindow {
  start: number;
  payments: number;
  refunds: number;
}

export class PaymentAbuseDetector {
  private readonly now: () => number;
  private readonly minSampleForRefundRatio: number;
  private readonly listeners = new Set<
    (event: SuspiciousActivityEvent) => void
  >();
  private readonly payerPayments = new Map<string, number[]>();
  private readonly merchantWindows = new Map<string, MerchantWindow>();
  private readonly paymentTimestamps = new Map<
    string,
    { timestamp: number; payer: string; merchant: string; amount: number }
  >();

  constructor(options: PaymentAbuseDetectorOptions = {}) {
    this.now = options.now ?? Date.now;
    this.minSampleForRefundRatio = options.minSampleForRefundRatio ?? 10;
    if (options.onSuspiciousActivity) {
      this.listeners.add(options.onSuspiciousActivity);
    }
  }

  /** Subscribe to suspicious activity events. Returns an unsubscribe function. */
  onSuspiciousActivity(
    listener: (event: SuspiciousActivityEvent) => void,
  ): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Record a payment and evaluate payment-velocity rules. */
  recordPayment(record: PaymentRecord): SuspiciousActivityEvent[] {
    const t = record.timestamp ?? this.now();
    const emitted: SuspiciousActivityEvent[] = [];

    // Per-payer sliding window.
    const timestamps = this.payerPayments.get(record.payer) ?? [];
    const cutoff = t - PAYMENT_VELOCITY_WINDOW_MS;
    const recent = timestamps.filter((ts) => ts > cutoff);
    recent.push(t);
    this.payerPayments.set(record.payer, recent);

    if (recent.length > PAYMENT_VELOCITY_MAX_PAYMENTS) {
      emitted.push({
        reasonCode: "PAYMENT_VELOCITY_EXCEEDED",
        account: record.payer,
        merchant: record.merchant,
        payer: record.payer,
        amount: record.amount,
        timestamp: t,
        details: `${recent.length} payments from payer ${record.payer} within ${PAYMENT_VELOCITY_WINDOW_MS}ms (limit ${PAYMENT_VELOCITY_MAX_PAYMENTS})`,
      });
    }

    // Per-merchant sliding window.
    const mw = this.merchantWindow(record.merchant, t);
    mw.payments += 1;

    // Remember the payment so a later refund can be correlated.
    this.paymentTimestamps.set(record.paymentId, {
      timestamp: t,
      payer: record.payer,
      merchant: record.merchant,
      amount: record.amount,
    });

    this.emitAll(emitted);
    return emitted;
  }

  /** Record a refund and evaluate refund-rate and round-trip rules. */
  recordRefund(record: RefundRecord): SuspiciousActivityEvent[] {
    const t = record.timestamp ?? this.now();
    const emitted: SuspiciousActivityEvent[] = [];

    const mw = this.merchantWindow(record.merchant, t);
    mw.refunds += 1;

    if (
      mw.payments >= this.minSampleForRefundRatio &&
      mw.refunds / mw.payments > REFUND_RATE_THRESHOLD
    ) {
      emitted.push({
        reasonCode: "HIGH_REFUND_RATE",
        account: record.merchant,
        merchant: record.merchant,
        payer: record.payer,
        amount: record.amount,
        timestamp: t,
        details: `${Math.round((mw.refunds / mw.payments) * 100)}% refund rate over ${mw.payments} payments in ${REFUND_RATE_WINDOW_MS}ms`,
      });
    }

    const payment = this.paymentTimestamps.get(record.paymentId);
    if (payment) {
      const latency = t - payment.timestamp;
      if (latency >= 0 && latency <= ROUND_TRIP_WINDOW_MS) {
        emitted.push({
          reasonCode: "RAPID_PAYMENT_REFUND_ROUND_TRIP",
          account: record.payer ?? payment.payer,
          merchant: record.merchant,
          payer: record.payer ?? payment.payer,
          amount: record.amount ?? payment.amount,
          timestamp: t,
          details: `Payment ${record.paymentId} refunded after ${latency}ms (threshold ${ROUND_TRIP_WINDOW_MS}ms)`,
        });
      }
      this.paymentTimestamps.delete(record.paymentId);
    }

    this.emitAll(emitted);
    return emitted;
  }

  /** Forget all tracked state for a payer. */
  resetPayer(payer: string): void {
    this.payerPayments.delete(payer);
  }

  /** Forget all tracked state for a merchant. */
  resetMerchant(merchant: string): void {
    this.merchantWindows.delete(merchant);
  }

  private merchantWindow(merchant: string, t: number): MerchantWindow {
    let mw = this.merchantWindows.get(merchant);
    if (!mw || t - mw.start >= REFUND_RATE_WINDOW_MS) {
      mw = { start: t, payments: 0, refunds: 0 };
      this.merchantWindows.set(merchant, mw);
    }
    return mw;
  }

  private emitAll(events: SuspiciousActivityEvent[]): void {
    for (const event of events) {
      for (const listener of this.listeners) {
        listener(event);
      }
    }
  }
}
