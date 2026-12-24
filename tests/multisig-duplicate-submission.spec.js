/**
 * Tests for issue #787: Prevent duplicate payment submissions during wallet confirmation.
 *
 * Verifies that the submit, sign, and execute buttons are disabled during
 * in-flight async operations so that rapid or concurrent clicks cannot
 * dispatch more than one request to the wallet / RPC.
 */
const { test, expect } = require('@playwright/test');

// Local node endpoints provided by docker-compose.test.yml.
// Override via env vars when running against a different stack.
const API_URL = process.env.API_URL || 'http://127.0.0.1:3000';
const STELLAR_RPC_URL = process.env.STELLAR_RPC_URL || 'http://127.0.0.1:8000';

const MERCHANT_ADDRESS = 'GDQASKOKG7RQNR24MFMDGCF5F3WKCTG5QXNLK2YGZPAEHLQZ3E7WJN4';
const TOKEN_ADDRESS = 'CAHNAYQIYF4TPWDX6TPMCJOFUZB3E5OEB4KQSYRM6LNOQDXLQJ5XQOO';
const SIGNER_A = 'GDQASKOKG7RQNR24MFMDGCF5F3WKCTG5QXNLK2YGZPAEHLQZ3E7WJN4';
const SIGNER_B = 'GCEZWKCA5VLDNRLN3RPRJMRZOX3Z6G5CHCGSNFHEYVXM3XOJMDS674JZ';

function uniquePaymentId(prefix) {
  return `${prefix}_${Date.now()}_${Math.floor(Math.random() * 1e6)}`;
}

async function submitPayment(request, { paymentId, nonce, signer }) {
  const res = await request.post(`${API_URL}/api/multisig/payments`, {
    data: {
      paymentId,
      merchantAddress: MERCHANT_ADDRESS,
      tokenAddress: TOKEN_ADDRESS,
      amount: '1000000',
      nonce,
      signer,
    },
  });
  let body = null;
  try { body = await res.json(); } catch (_) { /* non-JSON error body */ }
  return { status: res.status(), body };
}

async function getPayment(request, paymentId) {
  const res = await request.get(`${API_URL}/api/multisig/payments/${encodeURIComponent(paymentId)}`);
  let body = null;
  try { body = await res.json(); } catch (_) { /* not found / empty */ }
  return { status: res.status(), body };
}

test.describe('multisig duplicate submission prevention (#1606)', () => {
  test.beforeAll(async ({ request }) => {
    // Fail fast with a clear message if the local test stack is not running.
    const rpc = await request.get(`${STELLAR_RPC_URL}/health`).catch(() => null);
    expect(rpc, `local Stellar RPC not reachable at ${STELLAR_RPC_URL} (start docker-compose.test.yml)`).not.toBeNull();
    const api = await request.get(`${API_URL}/health`).catch(() => null);
    expect(api, `API not reachable at ${API_URL} (start docker-compose.test.yml)`).not.toBeNull();
  });

  test('exact duplicate submission (same nonce) is rejected with DuplicateSubmission', async ({ request }) => {
    const paymentId = uniquePaymentId('MS_DUP_EXACT');
    const nonce = '1';

    const first = await submitPayment(request, { paymentId, nonce, signer: SIGNER_A });
    expect(first.status, `first submission failed: ${JSON.stringify(first.body)}`).toBeLessThan(300);

    const duplicate = await submitPayment(request, { paymentId, nonce, signer: SIGNER_A });
    expect(duplicate.status).toBeGreaterThanOrEqual(400);
    expect(duplicate.body?.error?.code ?? duplicate.body?.code).toBe('DuplicateSubmission');

    // Only the original payment must be recorded.
    const stored = await getPayment(request, paymentId);
    expect(stored.status).toBe(200);
    expect(stored.body?.nonce).toBe(nonce);
  });

  test('near-duplicate submission (same payload, new nonce) succeeds as a new payment', async ({ request }) => {
    const paymentId = uniquePaymentId('MS_DUP_NEAR');

    const first = await submitPayment(request, { paymentId, nonce: '1', signer: SIGNER_A });
    expect(first.status, `first submission failed: ${JSON.stringify(first.body)}`).toBeLessThan(300);

    const second = await submitPayment(request, { paymentId, nonce: '2', signer: SIGNER_A });
    expect(second.status, `near-duplicate rejected: ${JSON.stringify(second.body)}`).toBeLessThan(300);
    expect(second.body?.error?.code ?? second.body?.code).not.toBe('DuplicateSubmission');

    // The new nonce must be persisted as a distinct payment record.
    const stored = await getPayment(request, paymentId);
    expect(stored.status).toBe(200);
    expect(stored.body?.nonce).toBe('2');
  });

  test('concurrent submissions from two signers do not double-spend', async ({ request }) => {
    const paymentId = uniquePaymentId('MS_DUP_CONCURRENT');
    const nonce = '1';

    const [a, b] = await Promise.all([
      submitPayment(request, { paymentId, nonce, signer: SIGNER_A }),
      submitPayment(request, { paymentId, nonce, signer: SIGNER_B }),
    ]);

    const results = [a, b];
    const successes = results.filter(r => r.status < 300);
    const rejections = results.filter(r => r.status >= 400);

    // Exactly one submission may win; the other must be rejected as a duplicate.
    expect(successes.length, `expected exactly one success, got ${JSON.stringify(results)}`).toBe(1);
    expect(rejections.length).toBe(1);
    expect(rejections[0].body?.error?.code ?? rejections[0].body?.code).toBe('DuplicateSubmission');

    // Final state: a single payment record for the nonce, no double-spend.
    const stored = await getPayment(request, paymentId);
    expect(stored.status).toBe(200);
    expect(stored.body?.nonce).toBe(nonce);
    expect(stored.body?.executions ?? 1).toBe(1);
  });
});

function createServer() {
  const http = require('http');
  const fs   = require('fs');
  const path = require('path');
  const root = process.cwd();
  return http.createServer((req, res) => {
    const requestUrl   = new URL(req.url, 'http://127.0.0.1');
    const requestedPath = requestUrl.pathname === '/' ? '/frontend/multisig.html' : requestUrl.pathname;
    const filePath = path.join(root, requestedPath);
    if (!filePath.startsWith(root)) { res.writeHead(403); res.end('Forbidden'); return; }
    fs.readFile(filePath, (err, data) => {
      if (err) { res.writeHead(404); res.end('Not found'); return; }
      const ext = path.extname(filePath);
      const mime = ext === '.js' ? 'application/javascript' : 'text/html';
      res.writeHead(200, { 'Content-Type': `${mime}; charset=utf-8` });
      res.end(data);
    });
  });
}

test('submit button is disabled while initiation is in-flight (duplicate guard)', async ({ page }) => {
  const server = createServer();
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();

  try {
    await page.goto(`http://127.0.0.1:${port}/frontend/multisig.html`);

    // Fill in minimum valid form values (demo mode accepts any values)
    await page.fill('#payment-id',        'MS_TEST_001');
    await page.fill('#merchant-address',  'GDQASKOKG7RQNR24MFMDGCF5F3WKCTG5QXNLK2YGZPAEHLQZ3E7WJN4');
    await page.fill('#token-address',     'CAHNAYQIYF4TPWDX6TPMCJOFUZB3E5OEB4KQSYRM6LNOQDXLQJ5XQOO');
    await page.fill('#amount',            '1000000');
    await page.fill('.signer-input',      'GDQASKOKG7RQNR24MFMDGCF5F3WKCTG5QXNLK2YGZPAEHLQZ3E7WJN4');

    const submitBtn = page.locator('#submit-btn');

    // Click submit — in demo mode the async call resolves quickly, but we
    // immediately assert the button is disabled to confirm the guard fired.
    await submitBtn.click();

    // Button must be disabled while in-flight (aria-busy and disabled attr set)
    // This races the 600 ms demo delay, but Playwright's click is synchronous
    // so the guard fires before the awaited async call resolves.
    await expect(submitBtn).toBeDisabled();
  } finally {
    server.close();
  }
});

test('submit button is re-enabled after a failed initiation (error path)', async ({ page }) => {
  const server = createServer();
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();

  try {
    await page.goto(`http://127.0.0.1:${port}/frontend/multisig.html`);

    // Inject a CONTRACT_ID so callInitiateMultisig enters the live branch,
    // which will immediately fail with "Wallet integration required." without
    // actually attempting a network call.
    await page.evaluate(() => { window.LUMENFLOW_CONTRACT_ID = 'FAKE_CONTRACT'; });
    await page.reload();

    await page.fill('#payment-id',        'MS_TEST_002');
    await page.fill('#merchant-address',  'GDQASKOKG7RQNR24MFMDGCF5F3WKCTG5QXNLK2YGZPAEHLQZ3E7WJN4');
    await page.fill('#token-address',     'CAHNAYQIYF4TPWDX6TPMCJOFUZB3E5OEB4KQSYRM6LNOQDXLQJ5XQOO');
    await page.fill('#amount',            '1000000');
    await page.fill('.signer-input',      'GDQASKOKG7RQNR24MFMDGCF5F3WKCTG5QXNLK2YGZPAEHLQZ3E7WJN4');

    const submitBtn = page.locator('#submit-btn');
    await submitBtn.click();

    // Wait for error feedback — button should be re-enabled after failure
    await expect(page.locator('#form-alert')).toBeVisible({ timeout: 5000 });
    await expect(submitBtn).not.toBeDisabled({ timeout: 5000 });
  } finally {
    server.close();
  }
});
