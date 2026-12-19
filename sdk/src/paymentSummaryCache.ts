import type { PaymentSummary } from "./types";

/** Maximum number of payment summaries kept in the cache. */
export const PAYMENT_SUMMARY_CACHE_MAX_ENTRIES = 500;

/** How long a cached payment summary stays valid (30 seconds). */
export const PAYMENT_SUMMARY_CACHE_TTL_MS = 30_000;

interface CacheEntry {
  summary: PaymentSummary;
  expiresAt: number;
}

/**
 * Small in-memory LRU cache with a time-to-live, keyed by `order_id`.
 *
 * Dashboards render payment lists that call `getPaymentSummary` for each
 * visible row on every render cycle. Caching identical lookups for a short
 * window removes the redundant RPC round-trips without hiding refunds or
 * status changes, because the client invalidates the entry whenever it
 * submits one of those state changes.
 *
 * The cache is bounded (`maxEntries`) and evicts the least recently used
 * entry, so a long-lived client cannot grow without limit.
 */
export class PaymentSummaryCache {
  private readonly entries = new Map<string, CacheEntry>();

  constructor(
    private readonly maxEntries: number = PAYMENT_SUMMARY_CACHE_MAX_ENTRIES,
    private readonly ttlMs: number = PAYMENT_SUMMARY_CACHE_TTL_MS,
    private readonly now: () => number = () => Date.now()
  ) {}

  /** Returns the cached summary, or `undefined` on a miss or an expired entry. */
  get(orderId: string): PaymentSummary | undefined {
    const entry = this.entries.get(orderId);
    if (!entry) return undefined;

    if (entry.expiresAt <= this.now()) {
      this.entries.delete(orderId);
      return undefined;
    }

    // Re-insert to mark the entry as the most recently used one.
    this.entries.delete(orderId);
    this.entries.set(orderId, entry);
    return entry.summary;
  }

  /** Stores a summary and evicts the least recently used entries over the limit. */
  set(orderId: string, summary: PaymentSummary): void {
    if (this.maxEntries <= 0) return;

    this.entries.delete(orderId);
    this.entries.set(orderId, {
      summary,
      expiresAt: this.now() + this.ttlMs,
    });

    while (this.entries.size > this.maxEntries) {
      const oldest = this.entries.keys().next();
      if (oldest.done) break;
      this.entries.delete(oldest.value);
    }
  }

  /** Drops the entry for one order, e.g. after a refund or status change. */
  invalidate(orderId: string): void {
    this.entries.delete(orderId);
  }

  /** Drops every entry. */
  clear(): void {
    this.entries.clear();
  }

  /** Number of entries currently held by the cache. */
  get size(): number {
    return this.entries.size;
  }
}
