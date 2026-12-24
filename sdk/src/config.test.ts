import {
  getDefaultConfig,
  resolveConfig,
  LumenFlowClient,
  LumenFlowConfigError,
  ResolvedLumenFlowConfig,
} from './config';

const VALID_CONTRACT_ID =
  'CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC';

describe('getDefaultConfig', () => {
  it('returns correct local preset', () => {
    const cfg = getDefaultConfig('local');
    expect(cfg.network).toBe('local');
    expect(cfg.rpcUrl).toBe('http://localhost:8000/soroban/rpc');
    expect(cfg.horizonUrl).toBe('http://localhost:8000');
    expect(cfg.networkPassphrase).toBe('Standalone Network ; February 2017');
  });

  it('returns correct testnet preset', () => {
    const cfg = getDefaultConfig('testnet');
    expect(cfg.network).toBe('testnet');
    expect(cfg.rpcUrl).toBe('https://soroban-testnet.stellar.org');
    expect(cfg.horizonUrl).toBe('https://horizon-testnet.stellar.org');
    expect(cfg.networkPassphrase).toBe('Test SDF Network ; September 2015');
  });

  it('returns correct mainnet preset', () => {
    const cfg = getDefaultConfig('mainnet');
    expect(cfg.network).toBe('mainnet');
    expect(cfg.horizonUrl).toBe('https://horizon.stellar.org');
    expect(cfg.networkPassphrase).toBe(
      'Public Global Stellar Network ; September 2015',
    );
  });

  it('all presets have rpcUrl, horizonUrl, and networkPassphrase populated', () => {
    for (const network of ['local', 'testnet', 'mainnet'] as const) {
      const cfg = getDefaultConfig(network);
      expect(cfg.rpcUrl).toBeTruthy();
      expect(cfg.horizonUrl).toBeTruthy();
      expect(cfg.networkPassphrase).toBeTruthy();
    }
  });
});

describe('resolveConfig', () => {
  it('fills defaults from preset when no overrides are provided', () => {
    const cfg = resolveConfig({ network: 'testnet' });
    expect(cfg.rpcUrl).toBe('https://soroban-testnet.stellar.org');
    expect(cfg.horizonUrl).toBe('https://horizon-testnet.stellar.org');
  });

  it('overrides rpcUrl when provided', () => {
    const cfg = resolveConfig({
      network: 'testnet',
      rpcUrl: 'https://my-rpc.example.com',
    });
    expect(cfg.rpcUrl).toBe('https://my-rpc.example.com');
    // Other fields still use preset defaults
    expect(cfg.horizonUrl).toBe('https://horizon-testnet.stellar.org');
  });

  it('overrides horizonUrl when provided', () => {
    const cfg = resolveConfig({
      network: 'mainnet',
      horizonUrl: 'https://my-horizon.example.com',
    });
    expect(cfg.horizonUrl).toBe('https://my-horizon.example.com');
    expect(cfg.networkPassphrase).toBe(
      'Public Global Stellar Network ; September 2015',
    );
  });

  it('overrides networkPassphrase when provided', () => {
    const cfg = resolveConfig({
      network: 'local',
      networkPassphrase: 'Custom Network ; 2024',
    });
    expect(cfg.networkPassphrase).toBe('Custom Network ; 2024');
  });

  it('includes contractId when provided', () => {
    const cfg = resolveConfig({
      network: 'testnet',
      contractId: 'CABC1234',
    });
    expect(cfg.contractId).toBe('CABC1234');
  });

  it('leaves contractId undefined when not provided', () => {
    const cfg = resolveConfig({ network: 'testnet' });
    expect(cfg.contractId).toBeUndefined();
  });

  it('includes turretEndpoint when a valid URL is provided', () => {
    const cfg = resolveConfig({
      network: 'testnet',
      turretEndpoint: 'https://turret.example.com/validate',
    });
    expect(cfg.turretEndpoint).toBe('https://turret.example.com/validate');
  });

  it('leaves turretEndpoint undefined when not provided', () => {
    const cfg = resolveConfig({ network: 'testnet' });
    expect(cfg.turretEndpoint).toBeUndefined();
  });

  it('throws when turretEndpoint is not a valid URL', () => {
    expect(() =>
      resolveConfig({ network: 'testnet', turretEndpoint: 'not-a-url' }),
    ).toThrow(/turretEndpoint/);
  });

  it('throws when turretEndpoint uses an unsupported protocol', () => {
    expect(() =>
      resolveConfig({
        network: 'testnet',
        turretEndpoint: 'ftp://turret.example.com/validate',
      }),
    ).toThrow(/turretEndpoint/);
  });
});

describe('LumenFlowClient', () => {
  it('exposes network as a read-only property', () => {
    const client = new LumenFlowClient({ network: 'testnet' });
    expect(client.network).toBe('testnet');
  });

  it('exposes fully resolved config', () => {
    const client = new LumenFlowClient({ network: 'mainnet' });
    const cfg: ResolvedLumenFlowConfig = client.config;
    expect(cfg.network).toBe('mainnet');
    expect(cfg.rpcUrl).toContain('mainnet');
    expect(cfg.horizonUrl).toContain('horizon.stellar.org');
  });

  it('uses custom rpcUrl override', () => {
    const client = new LumenFlowClient({
      network: 'testnet',
      rpcUrl: 'https://custom-rpc.example.com',
    });
    expect(client.config.rpcUrl).toBe('https://custom-rpc.example.com');
  });

  it('network property is consistent with config.network', () => {
    for (const net of ['local', 'testnet', 'mainnet'] as const) {
      const client = new LumenFlowClient({ network: net });
      expect(client.network).toBe(client.config.network);
    }
  });

  it('exposes configured turretEndpoint', () => {
    const client = new LumenFlowClient({
      network: 'testnet',
      turretEndpoint: 'https://turret.example.com/validate',
    });
    expect(client.config.turretEndpoint).toBe(
      'https://turret.example.com/validate',
    );
  });

  it('leaves turretEndpoint undefined when not configured', () => {
    const client = new LumenFlowClient({ network: 'testnet' });
    expect(client.config.turretEndpoint).toBeUndefined();
  });

  it('rejects an invalid turretEndpoint', () => {
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          turretEndpoint: 'invalid-endpoint',
        }),
    ).toThrow(/turretEndpoint/);
  });
});

describe('LumenFlowClient config validation', () => {
  it('constructs successfully with a valid config', () => {
    const client = new LumenFlowClient({
      network: 'testnet',
      rpcUrl: 'https://soroban-testnet.stellar.org',
      contractId: VALID_CONTRACT_ID,
      networkPassphrase: 'Test SDF Network ; September 2015',
    });
    expect(client.config.rpcUrl).toBe('https://soroban-testnet.stellar.org');
    expect(client.config.contractId).toBe(VALID_CONTRACT_ID);
    expect(client.config.networkPassphrase).toBe(
      'Test SDF Network ; September 2015',
    );
  });

  it('throws LumenFlowConfigError when rpcUrl is missing', () => {
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          rpcUrl: '',
          contractId: VALID_CONTRACT_ID,
        }),
    ).toThrow(LumenFlowConfigError);
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          rpcUrl: '',
          contractId: VALID_CONTRACT_ID,
        }),
    ).toThrow(/rpcUrl/);
  });

  it('throws LumenFlowConfigError when contractId is missing', () => {
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          contractId: '',
        }),
    ).toThrow(LumenFlowConfigError);
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          contractId: '',
        }),
    ).toThrow(/contractId/);
  });

  it('throws LumenFlowConfigError when networkPassphrase is missing', () => {
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          contractId: VALID_CONTRACT_ID,
          networkPassphrase: '',
        }),
    ).toThrow(LumenFlowConfigError);
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          contractId: VALID_CONTRACT_ID,
          networkPassphrase: '',
        }),
    ).toThrow(/networkPassphrase/);
  });

  it('throws LumenFlowConfigError when rpcUrl is not a valid URL', () => {
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          rpcUrl: 'not-a-url',
          contractId: VALID_CONTRACT_ID,
        }),
    ).toThrow(LumenFlowConfigError);
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          rpcUrl: 'not-a-url',
          contractId: VALID_CONTRACT_ID,
        }),
    ).toThrow(/rpcUrl/);
  });

  it('throws LumenFlowConfigError when contractId is not a valid Stellar contract address', () => {
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          contractId: 'not-a-contract',
        }),
    ).toThrow(LumenFlowConfigError);
    expect(
      () =>
        new LumenFlowClient({
          network: 'testnet',
          contractId: 'not-a-contract',
        }),
    ).toThrow(/contractId/);
  });
});
