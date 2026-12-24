import { test, expect, Page } from '@playwright/test';

const API_URL = process.env.API_URL || 'http://localhost:3000';

// ---------------------------------------------------------------------------
// Contract mock helpers
// ---------------------------------------------------------------------------

interface Escrow {
  id: string;
  orderId: string;
  payer: string;
  merchant: string;
  amount: string;
  unlockAt: number;
  status: 'Pending' | 'Released' | 'Cancelled' | 'Completed';
  createdAt?: number;
}

interface MockState {
  merchants: string[];
  escrows: Escrow[];
}

async function resetMockState(): Promise<void> {
  const res = await fetch(`${API_URL}/api/mock/reset`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
  });
  if (!res.ok) {
    throw new Error(`resetMockState failed: ${res.status} ${await res.text()}`);
  }
}

async function seedMerchant(address: string): Promise<void> {
  const res = await fetch(`${API_URL}/api/mock/merchants`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ address }),
  });
  if (!res.ok) {
    throw new Error(`seedMerchant failed: ${res.status} ${await res.text()}`);
  }
}

async function seedEscrow(escrow: Partial<Escrow>): Promise<Escrow> {
  const res = await fetch(`${API_URL}/api/mock/escrows`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(escrow),
  });
  if (!res.ok) {
    throw new Error(`seedEscrow failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as Escrow;
}

async function getEscrow(id: string): Promise<Escrow> {
  const res = await fetch(`${API_URL}/api/mock/escrows/${encodeURIComponent(id)}`);
  if (!res.ok) {
    throw new Error(`getEscrow failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as Escrow;
}

async function createEscrow(payload: {
  merchant: string;
  amount: string;
  unlockAt: number;
  orderId?: string;
}): Promise<Escrow> {
  const res = await fetch(`${API_URL}/api/mock/escrows`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ ...payload, status: 'Pending' }),
  });
  if (!res.ok) {
    throw new Error(`createEscrow failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as Escrow;
}

async function releaseEscrow(id: string): Promise<Escrow> {
  const res = await fetch(`${API_URL}/api/mock/escrows/${encodeURIComponent(id)}/release`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
  });
  if (!res.ok) {
    throw new Error(`releaseEscrow failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as Escrow;
}

async function cancelEscrow(id: string): Promise<Escrow> {
  const res = await fetch(`${API_URL}/api/mock/escrows/${encodeURIComponent(id)}/cancel`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
  });
  if (!res.ok) {
    throw new Error(`cancelEscrow failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as Escrow;
}

async function getMockState(): Promise<MockState> {
  const res = await fetch(`${API_URL}/api/mock/state`);
  if (!res.ok) {
    throw new Error(`getMockState failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as MockState;
}

// ---------------------------------------------------------------------------
// UI helpers
// ---------------------------------------------------------------------------

const PAYER_ADDRESS = 'GPAYERMOCKADDRESS0000000000000000000000000000000000000000';
const MERCHANT_ADDRESS = 'GMERCHANTMOCKADDRESS00000000000000000000000000000000000000';

async function connectMockWallet(page: Page, address: string = PAYER_ADDRESS): Promise<void> {
  await page.goto('/');
  const connectButton = page.getByRole('button', { name: /connect wallet/i });
  await expect(connectButton).toBeVisible();
  await connectButton.click();

  // Mock wallet modal / provider selection
  const mockOption = page.getByRole('button', { name: /mock wallet/i });
  if (await mockOption.isVisible().catch(() => false)) {
    await mockOption.click();
  }

  // Wait for connected state
  await expect(page.getByText(/connected/i).first()).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText(address.slice(0, 6), { exact: false }).first()).toBeVisible({
    timeout: 15_000,
  });
}

async function switchToMerchantView(page: Page): Promise<void> {
  const merchantTab = page.getByRole('tab', { name: /merchant/i });
  if (await merchantTab.isVisible().catch(() => false)) {
    await merchantTab.click();
  } else {
    const merchantLink = page.getByRole('link', { name: /merchant/i });
    await expect(merchantLink).toBeVisible();
    await merchantLink.click();
  }
  await expect(page).toHaveURL(/merchant/i);
}

function futureUnixSeconds(offsetSeconds = 3600): number {
  return Math.floor(Date.now() / 1000) + offsetSeconds;
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

test.describe('@smoke Escrow lifecycle', () => {
  test.beforeEach(async () => {
    await resetMockState();
    await seedMerchant(MERCHANT_ADDRESS);
  });

  test('payer creates escrow → merchant views pending → merchant releases → receipt shows completed', async ({
    page,
  }) => {
    const unlockAt = futureUnixSeconds(3600);
    const amount = '100';

    // 1. Payer connects wallet and creates escrow via UI
    await connectMockWallet(page, PAYER_ADDRESS);

    await page.goto('/escrow/create');
    await expect(page.getByRole('heading', { name: /create escrow/i })).toBeVisible();

    await page.getByLabel(/merchant address/i).fill(MERCHANT_ADDRESS);
    await page.getByLabel(/amount/i).fill(amount);
    await page.getByLabel(/unlock/i).fill(String(unlockAt));

    const submitButton = page.getByRole('button', { name: /create escrow|submit/i });
    await expect(submitButton).toBeEnabled();
    await submitButton.click();

    // Wait for creation confirmation / redirect
    await expect(page.getByText(/escrow created|success/i).first()).toBeVisible({
      timeout: 15_000,
    });

    // Verify escrow exists in mock state
    const stateAfterCreate = await getMockState();
    expect(stateAfterCreate.escrows.length).toBeGreaterThan(0);
    const created = stateAfterCreate.escrows[stateAfterCreate.escrows.length - 1];
    expect(created.merchant.toLowerCase()).toBe(MERCHANT_ADDRESS.toLowerCase());
    expect(created.amount).toBe(amount);
    expect(created.status).toBe('Pending');

    const escrowId = created.id;
    const orderId = created.orderId || escrowId;

    // 2. Switch to merchant view and assert escrow shows Pending
    await switchToMerchantView(page);

    const escrowRow = page.locator(`[data-testid="escrow-row-${escrowId}"]`);
    if (await escrowRow.isVisible().catch(() => false)) {
      await expect(escrowRow.getByText(/pending/i)).toBeVisible();
    } else {
      await expect(page.getByText(escrowId).first()).toBeVisible({ timeout: 15_000 });
      await expect(page.getByText(/pending/i).first()).toBeVisible();
    }

    // 3. Merchant releases the escrow
    const releaseButton = page
      .locator(`[data-testid="release-escrow-${escrowId}"]`)
      .or(page.getByRole('button', { name: /release/i }).first());
    await expect(releaseButton).toBeVisible({ timeout: 15_000 });
    await expect(releaseButton).toBeEnabled();
    await releaseButton.click();

    // Confirm release if a confirmation dialog appears
    const confirmRelease = page.getByRole('button', { name: /confirm|release/i }).last();
    if (await confirmRelease.isVisible().catch(() => false)) {
      await confirmRelease.click();
    }

    await expect(page.getByText(/released|completed/i).first()).toBeVisible({
      timeout: 15_000,
    });

    // Verify mock state reflects release
    const released = await getEscrow(escrowId);
    expect(['Released', 'Completed']).toContain(released.status);

    // 4. Navigate to receipt and assert Completed badge
    await page.goto(`/receipt.html?orderId=${encodeURIComponent(orderId)}`);

    const statusBadge = page
      .locator('[data-testid="status-badge"]')
      .or(page.locator('.status-badge'))
      .or(page.getByText(/completed/i).first());
    await expect(statusBadge).toBeVisible({ timeout: 15_000 });
    await expect(statusBadge).toContainText(/completed/i);
  });

  test('payer creates escrow → payer cancels before unlock_at → funds returned', async ({
    page,
  }) => {
    const unlockAt = futureUnixSeconds(3600);
    const amount = '50';

    // 1. Payer connects wallet and creates escrow via UI
    await connectMockWallet(page, PAYER_ADDRESS);

    await page.goto('/escrow/create');
    await expect(page.getByRole('heading', { name: /create escrow/i })).toBeVisible();

    await page.getByLabel(/merchant address/i).fill(MERCHANT_ADDRESS);
    await page.getByLabel(/amount/i).fill(amount);
    await page.getByLabel(/unlock/i).fill(String(unlockAt));

    const submitButton = page.getByRole('button', { name: /create escrow|submit/i });
    await expect(submitButton).toBeEnabled();
    await submitButton.click();

    await expect(page.getByText(/escrow created|success/i).first()).toBeVisible({
      timeout: 15_000,
    });

    const stateAfterCreate = await getMockState();
    expect(stateAfterCreate.escrows.length).toBeGreaterThan(0);
    const created = stateAfterCreate.escrows[stateAfterCreate.escrows.length - 1];
    expect(created.status).toBe('Pending');
    expect(created.unlockAt).toBeGreaterThan(Math.floor(Date.now() / 1000));

    const escrowId = created.id;

    // 2. Payer cancels the escrow before unlock_at
    await page.goto(`/escrow/${encodeURIComponent(escrowId)}`);
    await expect(page.getByText(/pending/i).first()).toBeVisible({ timeout: 15_000 });

    const cancelButton = page
      .locator(`[data-testid="cancel-escrow-${escrowId}"]`)
      .or(page.getByRole('button', { name: /cancel/i }).first());
    await expect(cancelButton).toBeVisible({ timeout: 15_000 });
    await expect(cancelButton).toBeEnabled();
    await cancelButton.click();

    // Confirm cancellation if a confirmation dialog appears
    const confirmCancel = page.getByRole('button', { name: /confirm|cancel escrow|yes/i }).last();
    if (await confirmCancel.isVisible().catch(() => false)) {
      await confirmCancel.click();
    }

    // 3. Assert escrow status is Cancelled and funds-returned state is shown
    await expect(page.getByText(/cancelled/i).first()).toBeVisible({ timeout: 15_000 });
    await expect(
      page.getByText(/funds returned|refunded|returned to payer/i).first()
    ).toBeVisible({ timeout: 15_000 });

    const cancelled = await getEscrow(escrowId);
    expect(cancelled.status).toBe('Cancelled');
  });
});