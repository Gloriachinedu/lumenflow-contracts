import { ClientConfig, NETWORK_PRESETS } from "./types";
import { LumenFlowConfigError } from "./errors";

export class ConfigValidationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ConfigValidationError";
  }
}

const STELLAR_CONTRACT_ID_REGEX = /^C[A-Z2-7]{55}$/;

/**
 * Validate the configuration passed to LumenFlowClient at construction time.
 *
 * Ensures `rpcUrl` is a valid URL, `contractId` is a valid Stellar contract
 * address (StrKey format), and `networkPassphrase` is a non-empty string.
 *
 * @throws LumenFlowConfigError naming the invalid field when validation fails.
 */
export function validateClientConfig(config: ClientConfig): void {
  if (typeof config.rpcUrl !== "string" || config.rpcUrl.trim() === "") {
    throw new LumenFlowConfigError(
      "Invalid config: rpcUrl is required and must be a non-empty string."
    );
  }
  try {
    // eslint-disable-next-line no-new
    new URL(config.rpcUrl);
  } catch {
    throw new LumenFlowConfigError(
      `Invalid config: rpcUrl "${config.rpcUrl}" is not a valid URL.`
    );
  }

  if (
    typeof config.contractId !== "string" ||
    !STELLAR_CONTRACT_ID_REGEX.test(config.contractId)
  ) {
    throw new LumenFlowConfigError(
      `Invalid config: contractId "${String(
        config.contractId
      )}" is not a valid Stellar contract address.`
    );
  }

  if (
    typeof config.networkPassphrase !== "string" ||
    config.networkPassphrase.trim() === ""
  ) {
    throw new LumenFlowConfigError(
      "Invalid config: networkPassphrase is required and must be a non-empty string."
    );
  }
}

/**
 * Resolve the effective RPC URL and network passphrase from a ClientConfig.
 * Explicit values always override the named network preset.
 *
 * @throws ConfigValidationError when required fields are missing or invalid.
 */
export function resolveNetworkConfig(config: ClientConfig): {
  rpcUrl: string;
  networkPassphrase: string;
} {
  if (!config.contractId || config.contractId.trim() === "") {
    throw new ConfigValidationError("ClientConfig.contractId is required.");
  }

  const preset = config.network ? NETWORK_PRESETS[config.network] : undefined;

  const rpcUrl = config.rpcUrl ?? preset?.rpcUrl;
  const networkPassphrase =
    config.networkPassphrase ?? preset?.networkPassphrase;

  if (!rpcUrl) {
    throw new ConfigValidationError(
      "ClientConfig: rpcUrl is required when no named network preset is provided."
    );
  }
  if (!networkPassphrase) {
    throw new ConfigValidationError(
      "ClientConfig: networkPassphrase is required when no named network preset is provided."
    );
  }

  return { rpcUrl, networkPassphrase };
}

/**
 * Resolve the effective strict-mode flag from a ClientConfig.
 *
 * When `strict` is `true`, the client throws on SDK/contract version
 * incompatibility during initialization. When `strict` is `false` or
 * omitted (the default), an incompatible version only logs a warning.
 */
export function resolveStrictMode(config: ClientConfig): boolean {
  return config.strict === true;
}