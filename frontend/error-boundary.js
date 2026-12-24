/**
 * frontend/error-boundary.js
 *
 * Global error boundary for the frontend.
 *
 * - Installs `window.onerror` and `window.onunhandledrejection` handlers
 *   (idempotently, guarding against double registration).
 * - Normalizes error details and redacts sensitive values (private keys,
 *   secret keys, seeds, bearer tokens) before logging.
 * - Sends sanitized details to the monitoring stack (console.error and any
 *   configured monitoring hook) without ever displaying raw error details
 *   to users.
 * - Renders a reusable, accessible error state card with role="alert",
 *   a heading, a generic user-facing message, and a 'Try again' button that
 *   reloads the page or retries the last failed operation.
 *
 * Exports: initErrorBoundary(), renderErrorCard()
 * Auto-initializes when loaded in a browser.
 */

const INSTALLED_FLAG = '__errorBoundaryInstalled__';

const DEFAULT_OPTIONS = {
  title: 'Something went wrong',
  message:
    'An unexpected error occurred. Please try again. If the problem persists, refresh the page.',
  retryLabel: 'Try again',
  containerId: 'error-boundary-root',
  monitoringHook: null,
};

const SENSITIVE_PATTERNS = [
  // Private keys (hex, base58-ish, or PEM blocks)
  /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----/gi,
  /\b(private[_\s-]?key|priv[_\s-]?key|secret[_\s-]?key|secret|seed|mnemonic|passphrase|password|api[_\s-]?key|access[_\s-]?token|refresh[_\s-]?token|auth[_\s-]?token)\b\s*[:=]\s*["']?[^\s"',;]+["']?/gi,
  // Bearer tokens
  /\bBearer\s+[A-Za-z0-9\-._~+/]+=*/gi,
  // JWT-like tokens
  /\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\b/g,
  // Long hex strings (likely keys/seeds)
  /\b[0-9a-fA-F]{32,}\b/g,
  // Long base58-ish strings (likely keys/seeds)
  /\b[1-9A-HJ-NP-Za-km-z]{40,}\b/g,
];

const REDACTED = '[REDACTED]';

let installed = false;
let lastFailedOperation = null;
let currentOptions = { ...DEFAULT_OPTIONS };

/**
 * Redact sensitive values from a string.
 * @param {string} input
 * @returns {string}
 */
export function redactSensitive(input) {
  if (typeof input !== 'string' || input.length === 0) {
    return input;
  }
  let output = input;
  for (const pattern of SENSITIVE_PATTERNS) {
    output = output.replace(pattern, REDACTED);
  }
  return output;
}

/**
 * Recursively sanitize a value for logging.
 * @param {*} value
 * @param {number} [depth]
 * @returns {*}
 */
function sanitizeValue(value, depth = 0) {
  if (depth > 6) {
    return '[Truncated]';
  }
  if (value === null || value === undefined) {
    return value;
  }
  if (typeof value === 'string') {
    return redactSensitive(value);
  }
  if (typeof value === 'number' || typeof value === 'boolean') {
    return value;
  }
  if (value instanceof Error) {
    return {
      name: value.name,
      message: redactSensitive(value.message || ''),
      stack: redactSensitive(value.stack || ''),
    };
  }
  if (Array.isArray(value)) {
    return value.map((item) => sanitizeValue(item, depth + 1));
  }
  if (typeof value === 'object') {
    const result = {};
    for (const key of Object.keys(value)) {
      const lowerKey = key.toLowerCase();
      if (
        lowerKey.includes('private') ||
        lowerKey.includes('secret') ||
        lowerKey.includes('seed') ||
        lowerKey.includes('mnemonic') ||
        lowerKey.includes('password') ||
        lowerKey.includes('passphrase') ||
        lowerKey.includes('token') ||
        lowerKey.includes('apikey') ||
        lowerKey.includes('api_key')
      ) {
        result[key] = REDACTED;
      } else {
        result[key] = sanitizeValue(value[key], depth + 1);
      }
    }
    return result;
  }
  return String(value);
}

/**
 * Normalize an error-like value into a sanitized, loggable object.
 * @param {*} error
 * @param {object} [context]
 * @returns {object}
 */
export function normalizeError(error, context = {}) {
  let name = 'Error';
  let message = 'Unknown error';
  let stack = '';

  if (error instanceof Error) {
    name = error.name || name;
    message = error.message || message;
    stack = error.stack || '';
  } else if (typeof error === 'string') {
    message = error;
  } else if (error && typeof error === 'object') {
    name = error.name || name;
    message = error.message || JSON.stringify(sanitizeValue(error));
    stack = error.stack || '';
  } else if (error !== undefined && error !== null) {
    message = String(error);
  }

  return {
    name: redactSensitive(String(name)),
    message: redactSensitive(String(message)),
    stack: redactSensitive(String(stack)),
    timestamp: new Date().toISOString(),
    context: sanitizeValue(context),
  };
}

/**
 * Log sanitized error details to the monitoring stack.
 * @param {object} normalized
 */
function logToMonitoring(normalized) {
  try {
    // eslint-disable-next-line no-console
    console.error('[ErrorBoundary]', normalized);
  } catch (_) {
    // Ignore logging failures.
  }

  const hook = currentOptions.monitoringHook;
  if (typeof hook === 'function') {
    try {
      hook(normalized);
    } catch (_) {
      // Ignore monitoring hook failures.
    }
  } else if (
    typeof window !== 'undefined' &&
    window.__MONITORING__ &&
    typeof window.__MONITORING__.captureException === 'function'
  ) {
    try {
      window.__MONITORING__.captureException(normalized);
    } catch (_) {
      // Ignore monitoring hook failures.
    }
  }
}

/**
 * Render an accessible error state card.
 * @param {object} [options]
 * @param {string} [options.title]
 * @param {string} [options.message]
 * @param {string} [options.retryLabel]
 * @param {string} [options.containerId]
 * @param {Function} [options.onRetry]
 * @returns {HTMLElement|null}
 */
export function renderErrorCard(options = {}) {
  if (typeof document === 'undefined') {
    return null;
  }

  const opts = { ...DEFAULT_OPTIONS, ...options };
  const containerId = opts.containerId || DEFAULT_OPTIONS.containerId;

  let container = document.getElementById(containerId);
  if (!container) {
    container = document.createElement('div');
    container.id = containerId;
    container.style.position = 'fixed';
    container.style.inset = '0';
    container.style.display = 'flex';
    container.style.alignItems = 'center';
    container.style.justifyContent = 'center';
    container.style.zIndex = '9999';
    container.style.padding = '16px';
    container.style.boxSizing = 'border-box';
    (document.body || document.documentElement).appendChild(container);
  }

  container.innerHTML = '';

  const card = document.createElement('div');
  card.setAttribute('role', 'alert');
  card.setAttribute('aria-live', 'assertive');
  card.setAttribute('aria-atomic', 'true');
  card.className = 'error-boundary-card';
  card.style.maxWidth = '420px';
  card.style.width = '100%';
  card.style.background = '#ffffff';
  card.style.color = '#1f2937';
  card.style.border = '1px solid #e5e7eb';
  card.style.borderRadius = '12px';
  card.style.boxShadow = '0 10px 25px rgba(0, 0, 0, 0.15)';
  card.style.padding = '24px';
  card.style.fontFamily = 'system-ui, -apple-system, sans-serif';
  card.style.textAlign = 'center';

  const heading = document.createElement('h2');
  heading.textContent = opts.title;
  heading.style.margin = '0 0 12px';
  heading.style.fontSize = '20px';
  heading.style.fontWeight = '600';

  const message = document.createElement('p');
  message.textContent = opts.message;
  message.style.margin = '0 0 20px';
  message.style.fontSize = '14px';
  message.style.lineHeight = '1.5';
  message.style.color = '#4b5563';

  const retryButton = document.createElement('button');
  retryButton.type = 'button';
  retryButton.textContent = opts.retryLabel;
  retryButton.className = 'error-boundary-retry';
  retryButton.style.background = '#2563eb';
  retryButton.style.color = '#ffffff';
  retryButton.style.border = 'none';
  retryButton.style.borderRadius = '8px';
  retryButton.style.padding = '10px 20px';
  retryButton.style.fontSize = '14px';
  retryButton.style.fontWeight = '500';
  retryButton.style.cursor = 'pointer';

  retryButton.addEventListener('click', () => {
    try {
      if (typeof opts.onRetry === 'function') {
        opts.onRetry();
        return;
      }
      if (typeof lastFailedOperation === 'function') {
        const op = lastFailedOperation;
        lastFailedOperation = null;
        op();
        return;
      }
    } catch (_) {
      // Fall through to reload.
    }
    if (typeof window !== 'undefined' && typeof window.location !== 'undefined') {
      window.location.reload();
    }
  });

  card.appendChild(heading);
  card.appendChild(message);
  card.appendChild(retryButton);
  container.appendChild(card);

  return card;
}

/**
 * Handle an error: normalize, log, and render the error card.
 * @param {*} error
 * @param {object} [context]
 */
function handleError(error, context = {}) {
  const normalized = normalizeError(error, context);
  logToMonitoring(normalized);
  renderErrorCard();
}

/**
 * Install global error handlers idempotently.
 * @param {object} [options]
 * @returns {Function} uninstall function
 */
export function initErrorBoundary(options = {}) {
  currentOptions = { ...DEFAULT_OPTIONS, ...options };

  if (typeof window === 'undefined') {
    return () => {};
  }

  if (installed || window[INSTALLED_FLAG]) {
    return () => {};
  }

  installed = true;
  window[INSTALLED_FLAG] = true;

  const previousOnError = window.onerror;
  const previousOnUnhandledRejection = window.onunhandledrejection;

  window.onerror = function onError(message, source, lineno, colno, error) {
    handleError(error || message, {
      type: 'window.onerror',
      source: source ? String(source) : '',
      lineno: lineno || 0,
      colno: colno || 0,
    });
    if (typeof previousOnError === 'function') {
      try {
        return previousOnError.call(window, message, source, lineno, colno, error);
      } catch (_) {
        // Ignore previous handler failures.
      }
    }
    return false;
  };

  window.onunhandledrejection = function onUnhandledRejection(event) {
    const reason = event && 'reason' in event ? event.reason : event;
    handleError(reason, { type: 'window.onunhandledrejection' });
    if (typeof previousOnUnhandledRejection === 'function') {
      try {
        return previousOnUnhandledRejection.call(window, event);
      } catch (_) {
        // Ignore previous handler failures.
      }
    }
    return false;
  };

  return function uninstallErrorBoundary() {
    if (typeof window === 'undefined') {
      return;
    }
    window.onerror = previousOnError || null;
    window.onunhandledrejection = previousOnUnhandledRejection || null;
    installed = false;
    window[INSTALLED_FLAG] = false;
  };
}

/**
 * Register a retryable operation so the 'Try again' button can retry it.
 * @param {Function} operation
 */
export function setRetryOperation(operation) {
  lastFailedOperation = typeof operation === 'function' ? operation : null;
}

// Auto-initialize when loaded in a browser.
if (typeof window !== 'undefined' && typeof document !== 'undefined') {
  initErrorBoundary();
}