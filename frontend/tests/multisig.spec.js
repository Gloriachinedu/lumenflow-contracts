import { test, expect } from '@playwright/test';

test.describe('Multisig Payment Form Validation', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file://' + __dirname + '/../multisig.html');
  });

  test('should show error for invalid signer address', async ({ page }) => {
    // Fill in valid required fields
    await page.fill('#payment-id', 'MS_001');
    await page.fill('#merchant-address', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#token-address', 'CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#amount', '1000000');

    // Enter an invalid signer address (too short)
    await page.fill('.signer-input', 'INVALID');

    // Try to submit
    await page.click('#submit-btn');

    // Check that inline error is shown for the signer input
    const signerError = page.locator('.signer-err');
    await expect(signerError).toBeVisible();
    await expect(signerError).toHaveText('Invalid Stellar address');
  });

  test('should show error for signer address with wrong prefix', async ({ page }) => {
    // Fill in valid required fields
    await page.fill('#payment-id', 'MS_002');
    await page.fill('#merchant-address', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#token-address', 'CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#amount', '1000000');

    // Enter a signer address with wrong prefix (C instead of G)
    await page.fill('.signer-input', 'CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');

    // Try to submit
    await page.click('#submit-btn');

    // Check that inline error is shown
    const signerError = page.locator('.signer-err');
    await expect(signerError).toBeVisible();
  });

  test('should accept valid signer address', async ({ page }) => {
    // Fill in valid required fields
    await page.fill('#payment-id', 'MS_003');
    await page.fill('#merchant-address', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#token-address', 'CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#amount', '1000000');

    // Enter a valid signer address
    await page.fill('.signer-input', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');

    // Try to submit
    await page.click('#submit-btn');

    // Check that inline error is NOT shown
    const signerError = page.locator('.signer-err');
    await expect(signerError).not.toBeVisible();
  });

  test('should show error for invalid merchant address', async ({ page }) => {
    await page.fill('#payment-id', 'MS_004');
    await page.fill('#merchant-address', 'INVALID');
    await page.fill('#token-address', 'CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#amount', '1000000');
    await page.fill('.signer-input', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');

    await page.click('#submit-btn');

    const merchantError = page.locator('#err-merchant');
    await expect(merchantError).toBeVisible();
  });

  test('should show error for invalid token address', async ({ page }) => {
    await page.fill('#payment-id', 'MS_005');
    await page.fill('#merchant-address', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');
    await page.fill('#token-address', 'INVALID');
    await page.fill('#amount', '1000000');
    await page.fill('.signer-input', 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2');

    await page.click('#submit-btn');

    const tokenError = page.locator('#err-token');
    await expect(tokenError).toBeVisible();
  });
});

test.describe('Multisig Pending Approvals', () => {
  const SIGNER = 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2';

  const makePayment = (id) => ({
    payment_id: id,
    merchant: 'GD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2',
    token: 'CD6WUVRX7XJ6E5Q5K2L2K3K4K5K6K7K8K9K0K1K2K3K4K5K6K7K8K9K0K1K2',
    amount: '1000000',
    required_signers: [SIGNER, 'GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF'],
    signed_by: [],
  });

  test.beforeEach(async ({ page }) => {
    await page.goto('file://' + __dirname + '/../multisig.html');
  });

  test('should render pending payments for the signer', async ({ page }) => {
    const payments = [makePayment('MS_PENDING_1'), makePayment('MS_PENDING_2')];

    await page.route('**/rpc**', async (route) => {
      const body = route.request().postDataJSON();
      if (body && body.method === 'get_pending_multisig_payments') {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            jsonrpc: '2.0',
            id: body.id,
            result: { payments, total: payments.length, page: 1, page_size: 10 },
          }),
        });
        return;
      }
      await route.continue();
    });

    await page.fill('#pending-signer', SIGNER);
    await page.click('#load-pending-btn');

    const items = page.locator('.pending-payment-item');
    await expect(items).toHaveCount(2);
    await expect(items.nth(0)).toContainText('MS_PENDING_1');
    await expect(items.nth(1)).toContainText('MS_PENDING_2');
  });

  test('should load more pending payments via pagination', async ({ page }) => {
    const page1 = [makePayment('MS_PAGE_1'), makePayment('MS_PAGE_2')];
    const page2 = [makePayment('MS_PAGE_3')];

    await page.route('**/rpc**', async (route) => {
      const body = route.request().postDataJSON();
      if (body && body.method === 'get_pending_multisig_payments') {
        const params = body.params || {};
        const pageNum = params.page || 1;
        const result = pageNum === 1
          ? { payments: page1, total: 3, page: 1, page_size: 2 }
          : { payments: page2, total: 3, page: 2, page_size: 2 };
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({ jsonrpc: '2.0', id: body.id, result }),
        });
        return;
      }
      await route.continue();
    });

    await page.fill('#pending-signer', SIGNER);
    await page.click('#load-pending-btn');

    const items = page.locator('.pending-payment-item');
    await expect(items).toHaveCount(2);

    const loadMoreBtn = page.locator('#load-more-btn');
    await expect(loadMoreBtn).toBeVisible();
    await loadMoreBtn.click();

    await expect(items).toHaveCount(3);
    await expect(items.nth(2)).toContainText('MS_PAGE_3');
    await expect(loadMoreBtn).not.toBeVisible();
  });

  test('should show empty state when no payments are pending', async ({ page }) => {
    await page.route('**/rpc**', async (route) => {
      const body = route.request().postDataJSON();
      if (body && body.method === 'get_pending_multisig_payments') {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            jsonrpc: '2.0',
            id: body.id,
            result: { payments: [], total: 0, page: 1, page_size: 10 },
          }),
        });
        return;
      }
      await route.continue();
    });

    await page.fill('#pending-signer', SIGNER);
    await page.click('#load-pending-btn');

    const emptyState = page.locator('#pending-empty');
    await expect(emptyState).toBeVisible();
    await expect(page.locator('.pending-payment-item')).toHaveCount(0);
  });
});
