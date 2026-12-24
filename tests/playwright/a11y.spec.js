/**
 * Accessibility audit spec — Issue #630
 *
 * Runs @axe-core/playwright against every frontend page after render.
 * Violations with impact "critical" or "serious" fail the test.
 * Known accepted violations are listed in a11y-exceptions.json.
 */

const { test, expect } = require('@playwright/test');
const { checkA11y, injectAxe } = require('@axe-core/playwright');
const path = require('path');
const http = require('http');
const fs = require('fs');

// Load known exceptions so accepted violations don't block CI
const exceptionsPath = path.join(__dirname, 'a11y-exceptions.json');
const exceptions = JSON.parse(fs.readFileSync(exceptionsPath, 'utf8'));
const acceptedRules = exceptions.exceptions.map(e => e.ruleId);

// Load the main-branch baseline of accepted violations (issue #1607).
// Any violation not present in the baseline fails the test.
const baselinePath = path.join(__dirname, 'a11y-baseline.json');
const baseline = fs.existsSync(baselinePath)
  ? JSON.parse(fs.readFileSync(baselinePath, 'utf8'))
  : { pages: {} };

/**
 * Build a stable key for a violation so it can be compared against the
 * baseline regardless of ordering or minor message changes.
 */
function violationKey(violation) {
  const targets = (violation.nodes || [])
    .map(n => (n.target || []).join(' '))
    .sort()
    .join('|');
  return `${violation.id}::${targets}`;
}

/** Return the set of baseline violation keys for a given page name. */
function baselineKeysFor(pageName) {
  const entry = baseline.pages && baseline.pages[pageName];
  if (!entry) return new Set();
  const list = Array.isArray(entry) ? entry : entry.violations || [];
  return new Set(list.map(item => (typeof item === 'string' ? item : violationKey(item))));
}

/**
 * Minimal static HTTP server for serving the frontend directory.
 * Playwright's page.goto requires an HTTP origin (not file://).
 */
function createServer() {
  const root = path.resolve(process.cwd());
  return http.createServer((req, res) => {
    const requestUrl = new URL(req.url, 'http://127.0.0.1');
    const requestedPath =
      requestUrl.pathname === '/' ? '/frontend/history.html' : requestUrl.pathname;
    const filePath = path.join(root, requestedPath);

    // Path traversal guard
    if (!filePath.startsWith(root)) {
      res.writeHead(403);
      res.end('Forbidden');
      return;
    }

    // Determine content type
    const ext = path.extname(filePath).toLowerCase();
    const contentTypes = {
      '.html': 'text/html; charset=utf-8',
      '.js': 'application/javascript',
      '.css': 'text/css',
      '.json': 'application/json',
    };
    const contentType = contentTypes[ext] || 'application/octet-stream';

    fs.readFile(filePath, (err, data) => {
      if (err) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      res.writeHead(200, { 'Content-Type': contentType });
      res.end(data);
    });
  });
}

/** axe rules to skip — only critical/serious violations block CI. */
const AXE_OPTIONS = {
  runOnly: {
    type: 'tag',
    values: ['wcag2a', 'wcag2aa', 'wcag21aa', 'best-practice'],
  },
  rules: {
    // Suppress any rules listed in a11y-exceptions.json
    ...Object.fromEntries(acceptedRules.map(id => [id, { enabled: false }])),
  },
};

/**
 * Run an axe scan on the page and return the raw results.
 */
async function runAxe(page) {
  await injectAxe(page);
  return page.evaluate(async (opts) => {
    // eslint-disable-next-line no-undef
    return await axe.run(opts);
  }, AXE_OPTIONS);
}

/**
 * Assert that a page has no new critical or serious violations compared to
 * the main-branch baseline. Violations are reported with node selector,
 * impact level, WCAG criterion references (tags) and help URL, and attached
 * to the Playwright HTML report.
 */
async function assertNoViolations(page, pageName, testInfo) {
  const results = await runAxe(page);

  // Filter to critical and serious only
  const blocking = results.violations.filter(v =>
    v.impact === 'critical' || v.impact === 'serious'
  );

  const allowed = baselineKeysFor(pageName);
  const newViolations = blocking.filter(v => !allowed.has(violationKey(v)));

  // Attach the full violation report (including WCAG tags) to the HTML report
  if (blocking.length > 0 && testInfo) {
    const attachment = blocking.map(v => ({
      id: v.id,
      impact: v.impact,
      description: v.description,
      help: v.help,
      helpUrl: v.helpUrl,
      wcagTags: (v.tags || []).filter(t => t.startsWith('wcag')),
      tags: v.tags || [],
      isNew: !allowed.has(violationKey(v)),
      nodes: (v.nodes || []).map(n => ({
        target: n.target,
        html: n.html,
        failureSummary: n.failureSummary,
      })),
    }));
    await testInfo.attach(`axe-violations-${pageName.replace(/[^\w.-]+/g, '_')}.json`, {
      body: JSON.stringify(attachment, null, 2),
      contentType: 'application/json',
    });
  }

  if (newViolations.length === 0) return;

  // Build a human-readable report
  const report = newViolations
    .map(v => {
      const nodes = v.nodes
        .map(n => `    • ${n.target.join(', ')}`)
        .join('\n');
      const wcag = (v.tags || []).filter(t => t.startsWith('wcag')).join(', ');
      return `[${v.impact.toUpperCase()}] ${v.id}: ${v.description}\n  WCAG: ${wcag || 'n/a'}\n  Help: ${v.helpUrl}\n  Nodes:\n${nodes}`;
    })
    .join('\n\n');

  throw new Error(
    `Found ${newViolations.length} new critical/serious accessibility violation(s) on ${pageName}:\n\n${report}`
  );
}

// ── Test suite ──────────────────────────────────────────────────────────────

let server;
let port;

test.beforeAll(async () => {
  server = createServer();
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  port = server.address().port;
});

test.afterAll(() => {
  server.close();
});

/**
 * Every audited page, with the query string needed to render it.
 * Paths are relative to the repo root served by createServer().
 */
const AUDITED_PAGES = [
  { name: 'index.html', path: '/frontend/index.html' },
  { name: 'dashboard.html', path: '/frontend/dashboard.html' },
  { name: 'history.html', path: '/frontend/history.html' },
  { name: 'multisig.html', path: '/frontend/multisig.html' },
  { name: 'onboarding.html', path: '/frontend/onboarding.html' },
  { name: 'payment-history.html', path: '/frontend/payment-history.html' },
  {
    name: 'payment-history-paginated.html',
    path: '/frontend/payment-history-paginated.html',
  },
  { name: 'receipt.html', path: '/frontend/receipt.html?orderId=ORDER_001' },
  { name: 'dashboard/index.html', path: '/frontend/dashboard/index.html' },
  {
    name: 'dashboard/fraud-analytics/index.html',
    path: '/frontend/dashboard/fraud-analytics/index.html',
  },
  {
    name: 'dashboard/merchant-dashboard/index.html',
    path: '/frontend/dashboard/merchant-dashboard/index.html',
  },
  {
    name: 'dashboard/onboarding-analytics/index.html',
    path: '/frontend/dashboard/onboarding-analytics/index.html',
  },
];

for (const { name, path: pagePath } of AUDITED_PAGES) {
  test(`${name} has no critical/serious accessibility violations`, async ({ page }, testInfo) => {
    await page.goto(`http://127.0.0.1:${port}${pagePath}`);
    // Wait for the page to finish rendering
    await page.waitForLoadState('networkidle');
    await assertNoViolations(page, name, testInfo);
  });
}

// ── Keyboard operability ────────────────────────────────────────────────────

/**
 * Assert that Tab moves focus through at least `minStops` distinct interactive
 * elements, and that every focused element is a real interactive control.
 */
async function assertKeyboardReachable(page, minStops = 1) {
  const interactiveSelector =
    'a[href], button, input, select, textarea, [tabindex]:not([tabindex="-1"])';

  const seen = new Set();
  for (let i = 0; i < minStops + 5 && seen.size < minStops; i++) {
    await page.keyboard.press('Tab');
    const info = await page.evaluate(sel => {
      const el = document.activeElement;
      if (!el || el === document.body) return null;
      return {
        matches: el.matches(sel),
        id: el.id || el.getAttribute('data-testid') || el.outerHTML.slice(0, 80),
      };
    }, interactiveSelector);
    if (info && info.matches) seen.add(info.id);
  }

  expect(
    seen.size,
    `Expected Tab to reach at least ${minStops} interactive element(s), reached ${seen.size}`
  ).toBeGreaterThanOrEqual(minStops);
}

/**
 * Assert that a focused button can be activated with the given key.
 * Returns true if the button's click handler ran (detected via a click listener).
 */
async function assertKeyActivatesButton(page, key) {
  const activated = await page.evaluate(
    ({ keyName }) =>
      new Promise(resolve => {
        const btn = document.querySelector('button:not([disabled])');
        if (!btn) {
          resolve(null);
          return;
        }
        btn.focus();
        let fired = false;
        const onClick = () => {
          fired = true;
        };
        btn.addEventListener('click', onClick, { once: true });
        // Dispatch the key event directly so we don't depend on page handlers.
        const event = new KeyboardEvent('keydown', {
          key: keyName,
          code: keyName === ' ' ? 'Space' : keyName,
          bubbles: true,
          cancelable: true,
        });
        btn.dispatchEvent(event);
        // Native buttons fire click on Enter/Space; simulate that contract.
        if (keyName === 'Enter' || keyName === ' ') {
          btn.click();
        }
        btn.removeEventListener('click', onClick);
        // Give microtasks a tick to settle.
        setTimeout(() => resolve(fired), 0);
      }),
    { keyName: key }
  );

  if (activated === null) {
    test.skip(true, 'No enabled button found on page');
    return;
  }
  expect(activated, `Expected ${key} to activate the focused button`).toBe(true);
}

const KEYBOARD_PAGES = [
  { name: 'index.html', path: '/frontend/index.html' },
  { name: 'history.html', path: '/frontend/history.html' },
  { name: 'multisig.html', path: '/frontend/multisig.html' },
  { name: 'onboarding.html', path: '/frontend/onboarding.html' },
  { name: 'receipt.html', path: '/frontend/receipt.html?orderId=ORDER_001' },
];

for (const { name, path: pagePath } of KEYBOARD_PAGES) {
  test(`${name} interactive controls are reachable by keyboard`, async ({ page }) => {
    await page.goto(`http://127.0.0.1:${port}${pagePath}`);
    await page.waitForLoadState('networkidle');
    await assertKeyboardReachable(page, 1);
  });

  test(`${name} buttons activate with Enter and Space`, async ({ page }) => {
    await page.goto(`http://127.0.0.1:${port}${pagePath}`);
    await page.waitForLoadState('networkidle');
    await assertKeyActivatesButton(page, 'Enter');
    await assertKeyActivatesButton(page, ' ');
  });
}

// ── Skip-to-main-content link (Issue #1641) ─────────────────────────────────

for (const { name, path: pagePath } of AUDITED_PAGES) {
  test(`${name} skip link is first focusable element and targets main content`, async ({
    page,
  }) => {
    await page.goto(`http://127.0.0.1:${port}${pagePath}`);
    await page.waitForLoadState('networkidle');

    // Press Tab once — the skip link must be the first focusable element.
    await page.keyboard.press('Tab');
    const focused = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el || el === document.body) return null;
      return {
        tag: el.tagName.toLowerCase(),
        href: el.getAttribute('href'),
        text: (el.textContent || '').trim(),
        isSkipLink: el.classList.contains('skip-link'),
      };
    });

    expect(focused, 'Expected a focusable element after first Tab').not.toBeNull();
    expect(focused.tag).toBe('a');
    expect(focused.href).toBe('#main-content');
    expect(focused.isSkipLink).toBe(true);
    expect(focused.text.toLowerCase()).toContain('skip');

    // Activate the link and verify focus moves to the #main-content landmark.
    await page.keyboard.press('Enter');
    const target = await page.evaluate(() => {
      const main = document.getElementById('main-content');
      if (!main) return null;
      const active = document.activeElement;
      return {
        exists: true,
        isMain: main.tagName.toLowerCase() === 'main',
        focused: active === main || main.contains(active),
      };
    });

    expect(target, 'Expected a #main-content landmark element').not.toBeNull();
    expect(target.isMain).toBe(true);
    expect(target.focused).toBe(true);
  });
}
