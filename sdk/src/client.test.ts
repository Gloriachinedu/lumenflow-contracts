import { Client, ClientConfig } from './client';
import { LumenFlowError } from './errors';

// Mock the event poller module so subscribe() can be tested without real polling.
jest.mock('./eventPoller', () => {
  return {
    EventPoller: jest.fn().mockImplementation(() => {
      return {
        start: jest.fn(),
        stop: jest.fn(),
      };
    }),
  };
});

describe('Client', () => {
  describe('retry behavior', () => {
    it('should retry 503 errors up to maxAttempts times', async () => {
      const config: ClientConfig = {
        rpcUrl: 'https://soroban-testnet.stellar.org',
        contractId: 'test-contract-id',
        retryConfig: {
          maxAttempts: 3,
          initialDelayMs: 10,
          maxDelayMs: 100,
          backoffMultiplier: 2,
          jitterFactor: 0,
        },
      };

      const client = new Client(config);

      // Mock executeInvoke to throw 503 errors
      let attemptCount = 0;
      jest.spyOn(client as any, 'executeInvoke').mockImplementation(async () => {
        attemptCount++;
        const error: any = new Error('Service Unavailable');
        error.response = { status: 503 };
        throw error;
      });

      await expect(client.invoke('testMethod')).rejects.toThrow();

      // Should have attempted maxAttempts times
      expect(attemptCount).toBe(3);
    });

    it('should succeed on retry after transient error', async () => {
      const config: ClientConfig = {
        rpcUrl: 'https://soroban-testnet.stellar.org',
        contractId: 'test-contract-id',
        retryConfig: {
          maxAttempts: 3,
          initialDelayMs: 10,
          maxDelayMs: 100,
          backoffMultiplier: 2,
          jitterFactor: 0,
        },
      };

      const client = new Client(config);

      // Mock executeInvoke to fail once then succeed
      let attemptCount = 0;
      jest.spyOn(client as any, 'executeInvoke').mockImplementation(async () => {
        attemptCount++;
        if (attemptCount === 1) {
          const error: any = new Error('Service Unavailable');
          error.response = { status: 503 };
          throw error;
        }
        return { success: true };
      });

      const result = await client.invoke('testMethod');

      expect(result).toEqual({ success: true });
      expect(attemptCount).toBe(2);
    });

    it('should not retry non-retryable errors', async () => {
      const config: ClientConfig = {
        rpcUrl: 'https://soroban-testnet.stellar.org',
        contractId: 'test-contract-id',
        retryConfig: {
          maxAttempts: 3,
          initialDelayMs: 10,
        },
      };

      const client = new Client(config);

      let attemptCount = 0;
      jest.spyOn(client as any, 'executeInvoke').mockImplementation(async () => {
        attemptCount++;
        const error: any = new Error('Bad Request');
        error.response = { status: 400 };
        throw error;
      });

      await expect(client.invoke('testMethod')).rejects.toThrow();

      // Should only attempt once (no retry for 400)
      expect(attemptCount).toBe(1);
    });
  });

  describe('LumenFlowError propagation', () => {
    it('should not retry LumenFlowError (business logic errors)', async () => {
      const config: ClientConfig = {
        rpcUrl: 'https://soroban-testnet.stellar.org',
        contractId: 'test-contract-id',
        retryConfig: {
          maxAttempts: 3,
          initialDelayMs: 10,
        },
      };

      const client = new Client(config);

      let attemptCount = 0;
      jest.spyOn(client as any, 'executeInvoke').mockImplementation(async () => {
        attemptCount++;
        throw new LumenFlowError(50); // PaymentAlreadyExists
      });

      await expect(client.invoke('testMethod')).rejects.toThrow(LumenFlowError);

      // Should only attempt once (no retry for business logic errors)
      expect(attemptCount).toBe(1);
    });
  });

  describe('subscribe', () => {
    const baseConfig: ClientConfig = {
      rpcUrl: 'https://soroban-testnet.stellar.org',
      contractId: 'test-contract-id',
    };

    beforeEach(() => {
      jest.useFakeTimers();
    });

    afterEach(() => {
      jest.useRealTimers();
      jest.clearAllMocks();
    });

    it('should call handler with a typed payload when an event is polled', async () => {
      const client = new Client(baseConfig);
      const handler = jest.fn();

      // Simulate the poller delivering a decoded (typed) event payload.
      const typedEvent = { type: 'payment_created', paymentId: 'p-1', amount: '100' };
      jest
        .spyOn(client as any, 'pollEvents')
        .mockResolvedValue([typedEvent]);

      const unsubscribe = client.subscribe('payment_created', handler);

      // Advance one polling interval (default 5s) and flush pending promises.
      await jest.advanceTimersByTimeAsync(5000);

      expect(handler).toHaveBeenCalledTimes(1);
      expect(handler).toHaveBeenCalledWith(typedEvent);

      unsubscribe();
    });

    it('should stop calling handler and clear the interval after unsubscribe', async () => {
      const client = new Client(baseConfig);
      const handler = jest.fn();

      const typedEvent = { type: 'payment_created', paymentId: 'p-1' };
      jest
        .spyOn(client as any, 'pollEvents')
        .mockResolvedValue([typedEvent]);

      const unsubscribe = client.subscribe('payment_created', handler);

      await jest.advanceTimersByTimeAsync(5000);
      expect(handler).toHaveBeenCalledTimes(1);

      unsubscribe();

      // No further handler calls after unsubscribing.
      await jest.advanceTimersByTimeAsync(20000);
      expect(handler).toHaveBeenCalledTimes(1);
      expect(jest.getTimerCount()).toBe(0);
    });

    it('should not crash the poller when the handler throws', async () => {
      const client = new Client(baseConfig);
      const handler = jest.fn(() => {
        throw new Error('handler boom');
      });

      const firstEvent = { type: 'payment_created', paymentId: 'p-1' };
      const secondEvent = { type: 'payment_created', paymentId: 'p-2' };
      jest
        .spyOn(client as any, 'pollEvents')
        .mockResolvedValueOnce([firstEvent])
        .mockResolvedValueOnce([secondEvent]);

      const unsubscribe = client.subscribe('payment_created', handler);

      // First poll: handler throws but poller keeps running.
      await jest.advanceTimersByTimeAsync(5000);
      expect(handler).toHaveBeenCalledTimes(1);

      // Second poll: subsequent event is still delivered.
      await jest.advanceTimersByTimeAsync(5000);
      expect(handler).toHaveBeenCalledTimes(2);
      expect(handler).toHaveBeenLastCalledWith(secondEvent);

      unsubscribe();
    });
  });

  describe('getDispute', () => {
  describe('listDisputes', () => {
    const baseConfig: ClientConfig = {
      rpcUrl: 'https://soroban-testnet.stellar.org',
      contractId: 'test-contract-id',
    };

    afterEach(() => {
      jest.clearAllMocks();
    });

    it('should return the full dispute record for an authorized party', async () => {
      const client = new Client(baseConfig);
      const disputeRecord = {
        dispute_id: 'd-1',
        payment_id: 'p-1',
        status: 'Open',
        reason: 'Service not rendered',
        evidence: ['evidence-hash-1'],
        outcome: null,
        created_at: 1700000000,
      jest.restoreAllMocks();
    });

    it('should invoke list_disputes with admin, status filter, page and limit', async () => {
      const client = new Client(baseConfig);
      const page = {
        disputes: [
          {
            id: 'd-1',
            payment_id: 'p-1',
            status: 'Open',
            opened_at: 100,
          },
        ],
        total: 1,
        page: 1,
        limit: 20,
      };

      const invokeSpy = jest
        .spyOn(client as any, 'executeInvoke')
        .mockResolvedValue(disputeRecord);

      const result = await client.getDispute('d-1');

      expect(result).toEqual(disputeRecord);
      expect(invokeSpy).toHaveBeenCalledWith(
        'get_dispute',
        expect.arrayContaining(['d-1']),
        expect.anything()
      );
    });

    it('should propagate DisputeNotFound errors', async () => {
        .mockResolvedValue(page);

      const result = await client.listDisputes(
        'GADMINADDRESS',
        'Open',
        1,
        20,
      );

      expect(invokeSpy).toHaveBeenCalledTimes(1);
      const [method, args] = invokeSpy.mock.calls[0];
      expect(method).toBe('list_disputes');
      expect(args).toEqual(['GADMINADDRESS', 'Open', 1, 20]);
      expect(result).toEqual(page);
    });

    it('should pass null status filter when omitted', async () => {
      const client = new Client(baseConfig);
      const page = { disputes: [], total: 0, page: 1, limit: 10 };

      const invokeSpy = jest
        .spyOn(client as any, 'executeInvoke')
        .mockResolvedValue(page);

      const result = await client.listDisputes('GADMINADDRESS', undefined, 1, 10);

      const [method, args] = invokeSpy.mock.calls[0];
      expect(method).toBe('list_disputes');
      expect(args).toEqual(['GADMINADDRESS', null, 1, 10]);
      expect(result).toEqual(page);
    });

    it('should surface LumenFlowError (Unauthorized) to the caller', async () => {
      const client = new Client(baseConfig);

      jest
        .spyOn(client as any, 'executeInvoke')
        .mockRejectedValue(new LumenFlowError(60)); // DisputeNotFound

      await expect(client.getDispute('missing-id')).rejects.toThrow(LumenFlowError);
    });

    it('should handle public outcome-only responses without sensitive fields', async () => {
      const client = new Client(baseConfig);
      const publicOutcome = {
        dispute_id: 'd-2',
        payment_id: 'p-2',
        status: 'Resolved',
        outcome: 'Refunded',
      };

      jest
        .spyOn(client as any, 'executeInvoke')
        .mockResolvedValue(publicOutcome);

      const result = await client.getDispute('d-2');

      expect(result).toEqual(publicOutcome);
      expect(result).not.toHaveProperty('evidence');
      expect(result).not.toHaveProperty('reason');
    });

    it('should propagate unauthorized access errors', async () => {
      const client = new Client(baseConfig);

      jest
        .spyOn(client as any, 'executeInvoke')
        .mockRejectedValue(new LumenFlowError(3)); // Unauthorized

      await expect(client.getDispute('d-3')).rejects.toThrow(LumenFlowError);
        .mockRejectedValue(new LumenFlowError(1)); // Unauthorized

      await expect(
        client.listDisputes('GNOTADMIN', 'Open', 1, 20),
      ).rejects.toThrow(LumenFlowError);
    });
  });

  describe('configuration', () => {
    it('should use default retry config when not provided', () => {
      const config: ClientConfig = {
        rpcUrl: 'https://soroban-testnet.stellar.org',
        contractId: 'test-contract-id',
      };

      const client = new Client(config);
      const retryConfig = client.getRetryConfig();

      expect(retryConfig.maxAttempts).toBe(5);
      expect(retryConfig.initialDelayMs).toBe(100);
      expect(retryConfig.maxDelayMs).toBe(10000);
    });

    it('should merge custom retry config with defaults', () => {
      const config: ClientConfig = {
        rpcUrl: 'https://soroban-testnet.stellar.org',
        contractId: 'test-contract-id',
        retryConfig: {
          maxAttempts: 10,
        },
      };

      const client = new Client(config);
      const retryConfig = client.getRetryConfig();

      expect(retryConfig.maxAttempts).toBe(10);
      expect(retryConfig.initialDelayMs).toBe(100); // default
      expect(retryConfig.maxDelayMs).toBe(10000); // default
    });
  });
});
