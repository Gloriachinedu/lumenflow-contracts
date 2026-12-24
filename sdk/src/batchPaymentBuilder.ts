import { LumenFlowValidationError } from './errors';

export interface BatchPaymentItem {
  orderId: string;
  amount: number;
  currency?: string;
  recipient?: string;
  memo?: string;
  [key: string]: unknown;
}

export const MAX_BATCH_SIZE = 100;

export class BatchPaymentBuilder {
  private items: BatchPaymentItem[] = [];

  /**
   * Appends a batch payment item and returns the builder for chaining.
   */
  add(item: BatchPaymentItem): this {
    this.items.push(item);
    return this;
  }

  /**
   * Returns the number of items currently collected.
   */
  get size(): number {
    return this.items.length;
  }

  /**
   * Removes all collected items.
   */
  clear(): this {
    this.items = [];
    return this;
  }

  /**
   * Validates all collected items, checks for duplicate order IDs,
   * and enforces MAX_BATCH_SIZE. Throws LumenFlowValidationError on failure.
   */
  validate(): this {
    if (this.items.length > MAX_BATCH_SIZE) {
      throw new LumenFlowValidationError(
        `Batch size ${this.items.length} exceeds MAX_BATCH_SIZE (${MAX_BATCH_SIZE})`,
      );
    }

    const seenOrderIds = new Set<string>();

    for (let i = 0; i < this.items.length; i++) {
      const item = this.items[i];

      if (!item || typeof item !== 'object') {
        throw new LumenFlowValidationError(
          `Batch item at index ${i} must be an object`,
        );
      }

      if (typeof item.orderId !== 'string' || item.orderId.trim() === '') {
        throw new LumenFlowValidationError(
          `Batch item at index ${i} is missing a valid orderId`,
        );
      }

      if (typeof item.amount !== 'number' || !Number.isFinite(item.amount) || item.amount <= 0) {
        throw new LumenFlowValidationError(
          `Batch item at index ${i} (orderId: ${item.orderId}) has an invalid amount`,
        );
      }

      if (seenOrderIds.has(item.orderId)) {
        throw new LumenFlowValidationError(
          `Duplicate orderId detected in batch: ${item.orderId}`,
        );
      }

      seenOrderIds.add(item.orderId);
    }

    return this;
  }

  /**
   * Validates the batch and returns the collected items.
   */
  build(): BatchPaymentItem[] {
    this.validate();
    return [...this.items];
  }
}