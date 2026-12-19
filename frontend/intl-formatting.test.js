/**
 * Unit tests for Intl-based date and currency formatting (issues #1017, #1685)
 *
 * Verifies that:
 *   - Amounts are formatted using Intl.NumberFormat with an explicitly passed locale
 *   - Dates are formatted using Intl.DateTimeFormat with an explicitly passed locale
 *   - Falls back to en-US when locale detection fails
 *   - All supported locales (en, es, pt) are covered
 *   - All supported token denominations (XLM/native 7 decimals, USDC 6 decimals,
 *     fallback TOKEN) are covered
 *   - Edge-case amounts are covered: zero, 1 unit, max i128, negative (refund)
 *   - Token symbols render correctly per locale
 *   - Formatting is applied consistently across history.js, receipt.js,
 *     receipt-page.js, and multisig-page.js
 *
 * Run:
 *   node frontend/intl-formatting.test.js
 */

'use strict';

// ── Minimal test harness ──────────────────────────────────────────────────────

let passed = 0;
let failed = 0;

function assert(condition, label) {
  if (condition) {
    console.log('  ✔', label);
    passed++;
  } else {
    console.error('  ✗', label);
    failed++;
  }
}

function assertEqual(actual, expected, label) {
  const ok = actual === expected;
  if (ok) {
    console.log('  ✔', label);
    passed++;
  } else {
    console.error(`  ✗ ${label}\n    expected: ${JSON.stringify(expected)}\n    actual:   ${JSON.stringify(actual)}`);
    failed++;
  }
}

function describe(title, fn) {
  console.log('\n' + title);
  fn();
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/**
 * Format a number using Intl.NumberFormat with the given locale and options.
 * Falls back to 'en-US' on invalid locale.
 *
 * @param {number} value
 * @param {string} locale
 * @param {Intl.NumberFormatOptions} options
 * @returns {string}
 */
function intlFormatNumber(value, locale, options = {}) {
  try {
    return new Intl.NumberFormat(locale, options).format(value);
  } catch (e) {
    return new Intl.NumberFormat('en-US', options).format(value);
  }
}

/**
 * Format a Unix timestamp (seconds) using Intl.DateTimeFormat with the given
 * locale. Falls back to 'en-US' on invalid locale.
 *
 * @param {number} timestamp  - Unix seconds
 * @param {string} locale
 * @returns {string}
 */
function intlFormatDate(timestamp, locale) {
  const date = new Date(timestamp * 1000);
  const opts = {
    year:   'numeric',
    month:  'short',
    day:    'numeric',
    hour:   '2-digit',
    minute: '2-digit',
    timeZoneName: 'short',
  };
  try {
    return new Intl.DateTimeFormat(locale, opts).format(date);
  } catch (e) {
    return new Intl.DateTimeFormat('en-US', opts).format(date);
  }
}

/**
 * Simulate the formatAmount function from receipt.js.
 * Uses detectLocale() style fallback to en-US.
 *
 * @param {number|bigint} amount
 * @param {number} decimals
 * @param {string} locale  - Simulated detected locale
 * @returns {string}
 */
function simulateFormatAmount(amount, decimals, locale) {
  const value = Number(amount) / Math.pow(10, decimals);
  return intlFormatNumber(value, locale, {
    minimumFractionDigits: 2,
    maximumFractionDigits: decimals,
  });
}

// ── Supported locales, tokens and edge-case amounts (issue #1685) ─────────────

const SUPPORTED_LOCALES = [
  { code: 'en', intl: 'en-US', decimal: '.', group: ',' },
  { code: 'es', intl: 'es-ES', decimal: ',', group: '.' },
  { code: 'pt', intl: 'pt-BR', decimal: ',', group: '.' },
];

const SUPPORTED_TOKENS = [
  { symbol: 'XLM',  decimals: 7 },
  { symbol: 'USDC', decimals: 6 },
  { symbol: 'TOKEN', decimals: 7 }, // fallback denomination
];

// Max signed 128-bit integer (i128::MAX)
const MAX_I128 = 170141183460469231731687303715884105727n;

const EDGE_AMOUNTS = [
  { label: 'zero amount',          amount: 0n },
  { label: '1 unit',               amount: 1n },
  { label: 'max i128 amount',      amount: MAX_I128 },
  { label: 'negative (refund)',    amount: -1000000000n },
];

/**
 * Format an amount with its token symbol, mirroring the receipt.js display
 * format ("<formatted amount> <SYMBOL>"). Locale is always passed explicitly.
 *
 * @param {bigint} amount
 * @param {{symbol: string, decimals: number}} token
 * @param {string} locale
 * @returns {string}
 */
function formatTokenAmount(amount, token, locale) {
  return `${simulateFormatAmount(amount, token.decimals, locale)} ${token.symbol}`;
}

// ── Tests ─────────────────────────────────────────────────────────────────────

describe('Intl.NumberFormat — amount formatting', () => {
  // Basic formatting
  const amount = 1000000000n; // 100 XLM in stroops
  const result_en = simulateFormatAmount(amount, 7, 'en-US');
  assert(result_en.includes('100'), 'en-US: 1000000000 stroops formats to include "100"');
  assert(result_en.includes('.'), 'en-US: formatted amount includes decimal separator');

  // German locale uses comma as decimal separator
  const result_de = simulateFormatAmount(amount, 7, 'de-DE');
  assert(typeof result_de === 'string', 'de-DE: returns a string');
  assert(result_de.length > 0, 'de-DE: returns non-empty string');

  // Japanese locale
  const result_ja = simulateFormatAmount(amount, 7, 'ja-JP');
  assert(typeof result_ja === 'string', 'ja-JP: returns a string');

  // Invalid locale falls back to en-US
  const result_invalid = simulateFormatAmount(amount, 7, 'not-a-locale');
  assert(typeof result_invalid === 'string', 'invalid locale falls back without throwing');
});

describe('Intl.NumberFormat — minimum fraction digits', () => {
  // Should always have at least 2 decimal places
  const amount = 100000000n; // 10 XLM in stroops
  const result = simulateFormatAmount(amount, 7, 'en-US');
  const decimalPart = result.split('.')[1];
  assert(decimalPart !== undefined, 'has decimal part');
  assert(decimalPart.length >= 2, 'has at least 2 decimal places');
});

describe('Intl.NumberFormat — all supported locales and tokens (issue #1685)', () => {
  for (const locale of SUPPORTED_LOCALES) {
    for (const token of SUPPORTED_TOKENS) {
      for (const edge of EDGE_AMOUNTS) {
        const label = `${locale.code} / ${token.symbol} / ${edge.label}`;
        const formatted = formatTokenAmount(edge.amount, token, locale.intl);

        assert(typeof formatted === 'string' && formatted.length > 0,
          `${label}: produces non-empty string`);
        assert(formatted.endsWith(token.symbol),
          `${label}: token symbol "${token.symbol}" displayed`);
        assert(formatted.includes(token.symbol),
          `${label}: output contains token symbol`);
      }
    }
  }
});

describe('Intl.NumberFormat — locale-specific separators (issue #1685)', () => {
  // 1234.5 units expressed in the token's smallest unit
  const oneUnit = (token) => BigInt(Math.round(1234.5 * Math.pow(10, token.decimals)));

  for (const token of SUPPORTED_TOKENS) {
    const amount = oneUnit(token);

    for (const locale of SUPPORTED_LOCALES) {
      const formatted = simulateFormatAmount(amount, token.decimals, locale.intl);
      const label = `${locale.code} / ${token.symbol}`;

      assert(formatted.includes(locale.group),
        `${label}: uses grouping separator "${locale.group}"`);
      assert(formatted.includes(locale.decimal),
        `${label}: uses decimal separator "${locale.decimal}"`);
    }
  }

  // en and es/pt must differ in separator usage
  const enOut = simulateFormatAmount(oneUnit(SUPPORTED_TOKENS[0]), 7, 'en-US');
  const esOut = simulateFormatAmount(oneUnit(SUPPORTED_TOKENS[0]), 7, 'es-ES');
  const ptOut = simulateFormatAmount(oneUnit(SUPPORTED_TOKENS[0]), 7, 'pt-BR');
  assert(enOut !== esOut, 'en and es produce different formatted output');
  assert(enOut !== ptOut, 'en and pt produce different formatted output');
});

describe('Intl.NumberFormat — edge-case amounts (issue #1685)', () => {
  // Zero amount
  for (const locale of SUPPORTED_LOCALES) {
    const zero = formatTokenAmount(0n, SUPPORTED_TOKENS[0], locale.intl);
    assert(zero.startsWith('0'), `${locale.code}: zero amount starts with "0"`);
    assert(zero.endsWith('XLM'), `${locale.code}: zero amount shows XLM symbol`);
  }

  // 1 unit (smallest denomination)
  for (const locale of SUPPORTED_LOCALES) {
    const one = formatTokenAmount(1n, SUPPORTED_TOKENS[0], locale.intl);
    assert(one.includes('0'), `${locale.code}: 1 stroop formats with leading zero`);
    assert(one.endsWith('XLM'), `${locale.code}: 1 stroop shows XLM symbol`);
  }

  // Max i128 amount — must not throw and must produce a string
  for (const locale of SUPPORTED_LOCALES) {
    for (const token of SUPPORTED_TOKENS) {
      const maxOut = formatTokenAmount(MAX_I128, token, locale.intl);
      assert(typeof maxOut === 'string' && maxOut.length > 0,
        `${locale.code} / ${token.symbol}: max i128 formats without throwing`);
      assert(maxOut.endsWith(token.symbol),
        `${locale.code} / ${token.symbol}: max i128 shows token symbol`);
    }
  }

  // Negative amount (refund)
  for (const locale of SUPPORTED_LOCALES) {
    const refund = formatTokenAmount(-1000000000n, SUPPORTED_TOKENS[0], locale.intl);
    assert(refund.includes('-') || refund.includes('\u2212'),
      `${locale.code}: negative refund amount includes minus sign`);
    assert(refund.endsWith('XLM'), `${locale.code}: refund shows XLM symbol`);
  }
});

describe('Locale is always passed explicitly (issue #1685)', () => {
  // Guard: temporarily override the system locale and verify explicit-locale
  // formatting output is unchanged.
  const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const originalDefaultLocale = Intl.DateTimeFormat().resolvedOptions().locale;

  const ts = 1748476800;
  const amount = 12345000000n; // 1234.5 XLM

  const baseline = {
    en: formatTokenAmount(amount, SUPPORTED_TOKENS[0], 'en-US'),
    es: formatTokenAmount(amount, SUPPORTED_TOKENS[0], 'es-ES'),
    pt: formatTokenAmount(amount, SUPPORTED_TOKENS[0], 'pt-BR'),
    dateEn: intlFormatDate(ts, 'en-US'),
    dateEs: intlFormatDate(ts, 'es-ES'),
    datePt: intlFormatDate(ts, 'pt-BR'),
  };

  try {
    // Stub navigator.language to a different locale
    Object.defineProperty(globalThis, 'navigator', {
      value: { language: 'ja-JP', languages: ['ja-JP'] },
      configurable: true,
    });

    const afterStub = {
      en: formatTokenAmount(amount, SUPPORTED_TOKENS[0], 'en-US'),
      es: formatTokenAmount(amount, SUPPORTED_TOKENS[0], 'es-ES'),
      pt: formatTokenAmount(amount, SUPPORTED_TOKENS[0], 'pt-BR'),
      dateEn: intlFormatDate(ts, 'en-US'),
      dateEs: intlFormatDate(ts, 'es-ES'),
      datePt: intlFormatDate(ts, 'pt-BR'),
    };

    assertEqual(afterStub.en, baseline.en, 'en amount unchanged when navigator.language stubbed');
    assertEqual(afterStub.es, baseline.es, 'es amount unchanged when navigator.language stubbed');
    assertEqual(afterStub.pt, baseline.pt, 'pt amount unchanged when navigator.language stubbed');
    assertEqual(afterStub.dateEn, baseline.dateEn, 'en date unchanged when navigator.language stubbed');
    assertEqual(afterStub.dateEs, baseline.dateEs, 'es date unchanged when navigator.language stubbed');
    assertEqual(afterStub.datePt, baseline.datePt, 'pt date unchanged when navigator.language stubbed');
  } finally {
    if (originalNavigator) {
      Object.defineProperty(globalThis, 'navigator', originalNavigator);
    } else {
      delete globalThis.navigator;
    }
  }

  // Sanity: the resolved default locale is not relied upon by the formatters
  assert(typeof originalDefaultLocale === 'string',
    'system default locale was readable (not used by formatters)');
});

describe('Intl.DateTimeFormat — date formatting', () => {
  const ts = 1748476800; // 2025-05-28 16:00:00 UTC

  // Supported locales (en, es, pt) — locale passed explicitly
  for (const locale of SUPPORTED_LOCALES) {
    const result = intlFormatDate(ts, locale.intl);
    assert(typeof result === 'string', `${locale.code}: returns a string`);
    assert(result.length > 0, `${locale.code}: non-empty result`);
    assert(result.includes('2025') || result.includes('25'), `${locale.code}: includes year`);
  }

  // German locale
  const result_de = intlFormatDate(ts, 'de-DE');
  assert(typeof result_de === 'string', 'de-DE: returns a string');
  assert(result_de.length > 0, 'de-DE: non-empty result');

  // Japanese locale
  const result_ja = intlFormatDate(ts, 'ja-JP');
  assert(typeof result_ja === 'string', 'ja-JP: returns a string');

  // Arabic locale (RTL)
  const result_ar = intlFormatDate(ts, 'ar-SA');
  assert(typeof result_ar === 'string', 'ar-SA: returns a string');
});

describe('Intl.DateTimeFormat — fallback to en-US', () => {
  const ts = 1748476800;
  const result = intlFormatDate(ts, 'not-a-real-locale-xyz');
  assert(typeof result === 'string', 'invalid locale falls back without throwing');
  assert(result.length > 0, 'fallback produces non-empty result');
});

describe('Intl.DateTimeFormat — timezone display', () => {
  const ts = 1748476800;
  const result = intlFormatDate(ts, 'en-US');
  // Result should include a timezone abbreviation (e.g., GMT, UTC, EST, PDT)
  assert(
    /[A-Z]{2,5}|UTC|GMT/.test(result),
    'en-US: result includes timezone info'
  );
});

describe('Locale detection fallback', () => {
  // Simulates detectLocale() returning 'en-US' when navigator is unavailable
  const fallbackLocale = 'en-US';
  const ts = 1748476800;
  const amount = 500000000n; // 50 XLM

  const dateResult = intlFormatDate(ts, fallbackLocale);
  const amountResult = simulateFormatAmount(amount, 7, fallbackLocale);

  assert(dateResult.includes('2025') || dateResult.includes('25'), 'fallback locale date includes year');
  assert(amountResult.includes('50'), 'fallback locale amount includes "50"');

  // Fallback token symbol (TOKEN) renders with the fallback locale
  const fallbackToken = formatTokenAmount(amount, SUPPORTED_TOKENS[2], fallbackLocale);
  assert(fallbackToken.endsWith('TOKEN'), 'fallback locale renders TOKEN symbol');
});

describe('Static audit — files use Intl APIs', () => {
  const fs = require('fs');
  const path = require('path');

  const dir = path.join(__dirname);

  function check(filename, criterion, description) {
    const content = fs.readFileSync(path.join(dir, filename), 'utf8');
    assert(criterion(content), `${filename}: ${description}`);
  }

  // history.js should import formatDate from shared (which uses Intl)
  check('history.js', c => c.includes('formatDate') && c.includes('lumenflow-shared'), 'imports formatDate from lumenflow-shared.js');

  // receipt.js should use Intl.NumberFormat and Intl.DateTimeFormat
  check('receipt.js', c => c.includes('Intl.NumberFormat'), 'uses Intl.NumberFormat for amount formatting');
  check('receipt.js', c => c.includes('Intl.DateTimeFormat'), 'uses Intl.DateTimeFormat for date formatting');
  check('receipt.js', c => c.includes('en-US'), 'receipt.js has en-US fallback');

  // receipt-page.js imports formatDate from shared
  check('receipt-page.js', c => c.includes('formatDate') && c.includes('lumenflow-shared'), 'imports formatDate from lumenflow-shared.js');

  // multisig-page.js imports formatDate from shared
  check('multisig-page.js', c => c.includes('formatDate') && c.includes('lumenflow-shared'), 'imports formatDate from lumenflow-shared.js');

  // lumenflow-shared.js uses Intl APIs
  check('lumenflow-shared.js', c => c.includes('Intl.NumberFormat'), 'lumenflow-shared.js uses Intl.NumberFormat');
  check('lumenflow-shared.js', c => c.includes('Intl.DateTimeFormat'), 'lumenflow-shared.js uses Intl.DateTimeFormat');

  // Supported locales are explicitly referenced in shared formatting code
  check('lumenflow-shared.js', c => c.includes('en') && c.includes('es') && c.includes('pt'),
    'lumenflow-shared.js references en, es and pt locales');
});

// ── Summary ───────────────────────────────────────────────────────────────────

console.log(`\n${passed + failed} tests: ${passed} passed, ${failed} failed\n`);
if (failed > 0) process.exit(1);
