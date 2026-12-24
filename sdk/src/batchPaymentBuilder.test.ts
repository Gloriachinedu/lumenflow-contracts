import { describe, it, expect } from 'vitest';
import { BatchPaymentBuilder } from './batchPaymentBuilder';
import { LumenFlowValidationError } from './errors';
import { MAX_BATCH_SIZE } from './constants';
import type { BatchPaymentItem } from './types';

const validItem = (overrides: Partial<BatchPaymentItem> = {}): BatchPaymentItem => ({
  orderId: 'order-1',
  destination: 'GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7',
  amount: '100',
  asset: 'XLM',
  ...overrides,
});

describe('BatchPaymentBuilder', () => {
  describe('fluent API', () => {
    it('returns the builder instance from add() for chaining', () => {
      const builder = new BatchPaymentBuilder();
      const result = builder.add(validItem());
      expect(result).toBe(builder);
    });

    it('supports chained add() calls', () => {
      const builder = new BatchPaymentBuilder()
        .add(validItem({ orderId: 'order-1' }))
        .add(validItem({ orderId: 'order-2' }));

      expect(builder).toBeInstanceOf(BatchPaymentBuilder);
      expect(builder.build()).toHaveLength(2);
    });

    it('returns the builder instance from validate()', () => {
      const builder = new BatchPaymentBuilder().add(validItem());
      expect(builder.validate()).toBe(builder);
    });
  });

  describe('build()', () => {
    it('builds a valid batch with multiple items and returns the array', () => {
      const items = [
        validItem({ orderId: 'order-1', amount: '100' }),
        validItem({ orderId: 'order-2', amount: '250' }),
        validItem({ orderId: 'order-3', amount: '50' }),
      ];

      const builder = new BatchPaymentBuilder();
      items.forEach((item) => builder.add(item));

      const result = builder.build();

      expect(Array.isArray(result)).toBe(true);
      expect(result).toHaveLength(3);
      expect(result).toEqual(items);
    });

    it('builds an empty batch when no items were added', () => {
      const result = new BatchPaymentBuilder().build();
      expect(result).toEqual([]);
    });

    it('throws LumenFlowValidationError when orderId is empty', () => {
      const builder = new BatchPaymentBuilder().add(validItem({ orderId: '' }));
      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('throws LumenFlowValidationError when destination address is invalid', () => {
      const builder = new BatchPaymentBuilder().add(
        validItem({ destination: 'not-a-valid-address' })
      );
      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('throws LumenFlowValidationError when amount is non-positive', () => {
      const builder = new BatchPaymentBuilder().add(validItem({ amount: '0' }));
      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('throws LumenFlowValidationError when amount is negative', () => {
      const builder = new BatchPaymentBuilder().add(validItem({ amount: '-10' }));
      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('throws LumenFlowValidationError when any item in a multi-item batch is invalid', () => {
      const builder = new BatchPaymentBuilder()
        .add(validItem({ orderId: 'order-1' }))
        .add(validItem({ orderId: 'order-2', amount: '-5' }));

      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });
  });

  describe('duplicate order IDs', () => {
    it('detects duplicate order IDs within the batch at build time', () => {
      const builder = new BatchPaymentBuilder()
        .add(validItem({ orderId: 'dup-order' }))
        .add(validItem({ orderId: 'dup-order' }));

      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('detects duplicate order IDs even when other items are unique', () => {
      const builder = new BatchPaymentBuilder()
        .add(validItem({ orderId: 'order-1' }))
        .add(validItem({ orderId: 'order-2' }))
        .add(validItem({ orderId: 'order-1' }));

      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('does not throw when order IDs are unique', () => {
      const builder = new BatchPaymentBuilder()
        .add(validItem({ orderId: 'order-1' }))
        .add(validItem({ orderId: 'order-2' }));

      expect(() => builder.build()).not.toThrow();
    });
  });

  describe('MAX_BATCH_SIZE', () => {
    it('throws LumenFlowValidationError when items exceed MAX_BATCH_SIZE', () => {
      const builder = new BatchPaymentBuilder();
      for (let i = 0; i < MAX_BATCH_SIZE + 1; i++) {
        builder.add(validItem({ orderId: `order-${i}` }));
      }

      expect(() => builder.build()).toThrow(LumenFlowValidationError);
    });

    it('allows a batch with exactly MAX_BATCH_SIZE items', () => {
      const builder = new BatchPaymentBuilder();
      for (let i = 0; i < MAX_BATCH_SIZE; i++) {
        builder.add(validItem({ orderId: `order-${i}` }));
      }

      const result = builder.build();
      expect(result).toHaveLength(MAX_BATCH_SIZE);
    });
  });
});