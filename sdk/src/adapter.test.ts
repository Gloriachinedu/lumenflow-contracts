import { WalletAdapter, FreighterAdapter, KeypairAdapter, Keypair, translateRpcError } from './adapter';
import {
  LumenFlowError,
  NetworkError,
  ValidationError,
  AuthenticationError,
  NotFoundError,
  RateLimitError,
  TimeoutError,
  InsufficientFundsError,
} from './errors';

describe('WalletAdapter', () => {
  describe('KeypairAdapter', () => {
    it('should generate a new keypair', () => {
      const adapter = KeypairAdapter.generate();
      expect(adapter).toBeInstanceOf(KeypairAdapter);
      expect(adapter.isConnected()).toBe(true);
    });

    it('should create adapter from secret key', () => {
      const keypair = KeypairAdapter.generate();
      const secretKey = (keypair as any).keypair.secretKey;
      const adapter = KeypairAdapter.fromSecretKey(secretKey);
      expect(adapter).toBeInstanceOf(KeypairAdapter);
      expect(adapter.isConnected()).toBe(true);
    });

    it('should return public key as hex string', async () => {
      const adapter = KeypairAdapter.generate();
      const publicKey = await adapter.getPublicKey();
      expect(typeof publicKey).toBe('string');
      expect(publicKey.length).toBe(64); // 32 bytes * 2 hex chars
    });

    it('should sign a payload', async () => {
      const adapter = KeypairAdapter.generate();
      const payload = Buffer.from('test payload');
      const signature = await adapter.signTransaction(payload);
      expect(signature).toBeInstanceOf(Buffer);
      expect(signature.length).toBe(64); // ed25519 signature is 64 bytes
    });

    it('should always be connected', () => {
      const adapter = KeypairAdapter.generate();
      expect(adapter.isConnected()).toBe(true);
    });
  });

  describe('FreighterAdapter', () => {
    it('should be disconnected when window is undefined', () => {
      const originalWindow = global.window;
      delete (global as any).window;
      
      const adapter = new FreighterAdapter();
      expect(adapter.isConnected()).toBe(false);
      
      global.window = originalWindow;
    });

    it('should be connected when freighter is available', () => {
      const originalWindow = global.window;
      (global as any).window = {
        freighter: {
          getConnectedAccount: jest.fn(),
          signTransaction: jest.fn(),
        },
      };
      
      const adapter = new FreighterAdapter();
      expect(adapter.isConnected()).toBe(true);
      
      global.window = originalWindow;
    });

    it('should throw error when getting public key while disconnected', async () => {
      const originalWindow = global.window;
      delete (global as any).window;
      
      const adapter = new FreighterAdapter();
      await expect(adapter.getPublicKey()).rejects.toThrow('Freighter wallet is not available');
      
      global.window = originalWindow;
    });

    it('should throw error when signing while disconnected', async () => {
      const originalWindow = global.window;
      delete (global as any).window;
      
      const adapter = new FreighterAdapter();
      const payload = Buffer.from('test');
      await expect(adapter.signTransaction(payload)).rejects.toThrow('Freighter wallet is not available');
      
      global.window = originalWindow;
    });
  });

  describe('translateRpcError', () => {
    type RpcErrorFixture = {
      code: string;
      expectedClass: new (...args: any[]) => LumenFlowError;
    };

    const rpcErrorFixtures: RpcErrorFixture[] = [
      { code: 'tx_bad_seq', expectedClass: ValidationError },
      { code: 'tx_bad_auth', expectedClass: AuthenticationError },
      { code: 'tx_insufficient_balance', expectedClass: InsufficientFundsError },
      { code: 'tx_not_found', expectedClass: NotFoundError },
      { code: 'tx_too_late', expectedClass: TimeoutError },
      { code: 'tx_too_early', expectedClass: TimeoutError },
      { code: 'tx_failed', expectedClass: NetworkError },
      { code: 'op_underfunded', expectedClass: InsufficientFundsError },
      { code: 'op_no_destination', expectedClass: NotFoundError },
      { code: 'op_bad_auth', expectedClass: AuthenticationError },
      { code: 'op_low_reserve', expectedClass: InsufficientFundsError },
      { code: 'rate_limit_exceeded', expectedClass: RateLimitError },
      { code: 'timeout', expectedClass: TimeoutError },
      { code: 'network_error', expectedClass: NetworkError },
      { code: 'invalid_request', expectedClass: ValidationError },
    ];

    it.each(rpcErrorFixtures)(
      'should map RPC error code "$code" to the expected LumenFlowError subclass',
      ({ code, expectedClass }) => {
        const error = translateRpcError({ code, message: `RPC error: ${code}` });
        expect(error).toBeInstanceOf(LumenFlowError);
        expect(error).toBeInstanceOf(expectedClass);
        expect(error.code).toBe(code);
      },
    );

    it('should preserve the original code for unknown RPC error codes', () => {
      const unknownCode = 'some_unknown_rpc_code';
      const error = translateRpcError({ code: unknownCode, message: 'Unknown error' });
      expect(error).toBeInstanceOf(LumenFlowError);
      expect(error.code).toBe(unknownCode);
    });

    it('should fall back to a LumenFlowError when the code is missing', () => {
      const error = translateRpcError({ message: 'No code provided' });
      expect(error).toBeInstanceOf(LumenFlowError);
      expect(error.code).toBeUndefined();
    });

    it('should fall back to a LumenFlowError when the code is undefined', () => {
      const error = translateRpcError({ code: undefined, message: 'Undefined code' });
      expect(error).toBeInstanceOf(LumenFlowError);
      expect(error.code).toBeUndefined();
    });

    it('should fall back to a LumenFlowError for a null response', () => {
      const error = translateRpcError(null);
      expect(error).toBeInstanceOf(LumenFlowError);
    });

    it('should fall back to a LumenFlowError for an undefined response', () => {
      const error = translateRpcError(undefined);
      expect(error).toBeInstanceOf(LumenFlowError);
    });

    it('should fall back to a LumenFlowError for a non-error response object', () => {
      const error = translateRpcError({ status: 'ok', result: {} });
      expect(error).toBeInstanceOf(LumenFlowError);
    });
  });
});
