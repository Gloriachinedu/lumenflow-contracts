/**
 * HTML snapshot tests for frontend/payment-history.html
 * Closes issue #1322
 *
 * Purpose: Capture the full DOM structure of the payment history page in its
 * loaded (demo-mode) state and fail CI when unintended structural changes are
 * introduced — e.g., missing table headers, broken filter controls, or absent
 * pagination controls.
 *
 * The tests normalise dynamic content (timestamps, live RPC data) by injecting
 * a deterministic mock before each test, so snapshots are stable across runs.
 *
 * ## Updating snapshots
 * When an intentional structural change is made, regenerate the baselines:
 *
 *   cd tests
 *   npm run test:update-snapshots
 *
 * Or with the Playwright CLI directly:
 *
 *   npx playwright test payment-history-snapshot --update-snapshots
 *
 * Commit the updated `.txt` snapshot files alongside your code change.
 * See CONTRIBUTING.md §Snapshot Tests for the full update workflow.
 */

import { test, expect, Page } from "@playwright/test";

const PAGE_URL = "/payment-history.html";

// ── Helpers ───────────────────────────────────────────────────────────────────

/**
 * Inject deterministic mock data so the page renders with fixed content and
 * does not attempt live RPC calls. This keeps snapshots reproducible.
 */
async function injectDemoMock(page: Page): Promise<void> {
  await page.addInitScript(() => {
    // Prevent live Soroban / Horizon requests
    (window as any).LUMENFLOW_CONTRACT_ID = "";
    (window as any).LUMENFLOW_MOCK_MODE = true;

    // Fixed epoch: 2026-01-15T10:00:00Z
    const FIXED_TS = 1736935200;

    // Override Date.now so relative timestamps are stable
    const OrigDate = Date;
    (window as any).Date = class extends OrigDate {
      constructor(...args: ConstructorParameters<typeof Date>) {
        // @ts-ignore
        super(...args);
      }
      static now() {
        return FIXED_TS * 1000;
      }
    };
  });
}

/**
 * Normalise the inner HTML of an element before snapshotting:
 *  - Strip inline timestamp values that change between renders
 *  - Strip dynamic data-* attributes
 *  - Collapse consecutive whitespace for readability
 */
function normalise(html: string): string {
  return html
    // Remove dynamic data attributes (e.g. data-cursor="ORDER_005")
    .replace(/data-cursor="[^"]*"/g, 'data-cursor="[cursor]"')
    // Remove ISO date strings so time-dependent values don't break snapshots
    .replace(
      /\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z?/g,
      "[datetime]"
    )
    // Normalise Unix timestamps embedded in data attributes
    .replace(/data-ts="\d+"/g, 'data-ts="[ts]"')
    // Collapse extra whitespace and trim
    .replace(/\s{2,}/g, " ")
    .trim();
}

// ── Fixtures ──────────────────────────────────────────────────────────────────

test.beforeEach(async ({ page }) => {
  await injectDemoMock(page);
  await page.goto(PAGE_URL);
  // Wait for the JS to render demo-mode rows (no network required)
  await page.waitForLoadState("domcontentloaded");
  // Allow the payment-history.js init cycle to complete
  await page.waitForTimeout(400);
});

// ── 1. Payment history table structure ───────────────────────────────────────

test("snapshot: payment history table structure", async ({ page }) => {
  // Wait for the skeleton loaders to be replaced by real rows
  await page.waitForFunction(() => {
    const tbody = document.querySelector<HTMLElement>("#table-body");
    if (!tbody) return false;
    // Either rows are present or the empty-state is shown
    const rows = tbody.querySelectorAll("tr:not(.skeleton-row)");
    const emptyState = document.querySelector<HTMLElement>("#empty-state");
    return rows.length > 0 || (emptyState && emptyState.style.display !== "none");
  }, { timeout: 10_000 });

  const tableHtml = await page.evaluate(() => {
    const table = document.querySelector("#history-table");
    return table ? table.outerHTML : "";
  });

  expect(tableHtml).toBeTruthy();
  const snapshot = normalise(tableHtml);
  expect(snapshot).toMatchSnapshot("payment-history-table.txt");
});

// ── 2. Table header columns ───────────────────────────────────────────────────

test("snapshot: payment history table header columns", async ({ page }) => {
  const headersHtml = await page.evaluate(() => {
    const thead = document.querySelector("#history-table thead");
    return thead ? thead.outerHTML : "";
  });

  expect(headersHtml).toBeTruthy();
  const snapshot = normalise(headersHtml);
  expect(snapshot).toMatchSnapshot("payment-history-table-headers.txt");
});

// ── 3. Filter controls structure ─────────────────────────────────────────────

test("snapshot: filter controls structure", async ({ page }) => {
  // The payment-history.html page uses a toolbar div for filter controls
  const filterHtml = await page.evaluate(() => {
    // Try .filter-panel first (history.html), then .toolbar (payment-history.html)
    const panel =
      document.querySelector(".filter-panel") ??
      document.querySelector('[role="search"]') ??
      document.querySelector(".toolbar");
    return panel ? panel.outerHTML : "";
  });

  expect(filterHtml).toBeTruthy();
  const snapshot = normalise(filterHtml);
  expect(snapshot).toMatchSnapshot("payment-history-filter-controls.txt");
});

// ── 4. Pagination controls structure ─────────────────────────────────────────

test("snapshot: pagination controls structure", async ({ page }) => {
  const paginationHtml = await page.evaluate(() => {
    // payment-history-paginated.html uses .pagination-bar; fall back to the
    // legacy .pagination container and any navigation landmark labelled
    // "pagination" so the snapshot keeps working across both pages.
    const nav =
      document.querySelector(".pagination-bar") ??
      document.querySelector(".pagination") ??
      document.querySelector(
        '[role="navigation"][aria-label*="pagination" i]'
      );
    return nav ? nav.outerHTML : "";
  });

  expect(paginationHtml).toBeTruthy();
  const snapshot = normalise(paginationHtml);
  expect(snapshot).toMatchSnapshot("payment-history-pagination.txt");
});

// ── 5. Full page structural landmark snapshot ─────────────────────────────────

test("snapshot: full page DOM skeleton (landmarks only)", async ({ page }) => {
  /**
   * Capture only the structural skeleton — element tags, IDs, and ARIA roles —
   * not the dynamic text content. This keeps the snapshot small and stable
   * while still catching structural regressions (missing sections, renamed IDs).
   */
  const skeleton = await page.evaluate((): string => {
    function walkSkeleton(el: Element, depth: number): string {
      const SKIP_TAGS = new Set(["SCRIPT", "STYLE", "LINK", "META"]);
      if (SKIP_TAGS.has(el.tagName)) return "";

      const indent = "  ".repeat(depth);
      const id = el.id ? ` id="${el.id}"` : "";
      const role = el.getAttribute("role")
        ? ` role="${el.getAttribute("role")}"`
        : "";
      const ariaLabel = el.getAttribute("aria-label")
        ? ` aria-label="${el.getAttribute("aria-label")}"`
        : "";
      const tag = el.tagName.toLowerCase();

      let out = `${indent}<${tag}${id}${role}${ariaLabel}>\n`;

      // Recurse only into structural elements, not deep into data rows
      const STRUCTURAL = new Set([
        "MAIN",
        "NAV",
        "HEADER",
        "FOOTER",
        "SECTION",
        "ARTICLE",
        "ASIDE",
        "FORM",
        "TABLE",
        "THEAD",
        "TBODY",
        "TFOOT",
        "TR",
        "DIV",
        "UL",
        "OL",
      ]);

      if (STRUCTURAL.has(el.tagName) && depth < 6) {
        for (const child of Array.from(el.children)) {
          out += walkSkeleton(child, depth + 1);
        }
      }

      out += `${indent}</${tag}>\n`;
      return out;
    }

    return walkSkeleton(document.body, 0);
  });

  expect(skeleton).toBeTruthy();
  expect(skeleton).toMatchSnapshot("payment-history-page-skeleton.txt");
});

// ── 6. Table body has rows (structural, not content) ─────────────────────────

test("structural: table body contains payment rows after load", async ({
  page,
}) => {
  await page.waitForFunction(() => {
    const tbody = document.querySelector("#table-body");
    if (!tbody) return false;
    const rows = tbody.querySelectorAll("tr:not(.skeleton-row)");
    const emptyState = document.querySelector<HTMLElement>("#empty-state");
    return (
      rows.length > 0 ||
      (emptyState !== null && emptyState.style.display !== "none")
    );
  }, { timeout: 10_000 });

  const rowCount = await page.evaluate(() => {
    const rows = document.querySelectorAll(
      "#table-body tr:not(.skeleton-row)"
    );
    return rows.length;
  });

  // In demo mode we always get at least one row
  expect(rowCount).toBeGreaterThan(0);
});

// ── 7. Table header count regression guard ────────────────────────────────────

test("structural: table has exactly 5 header columns", async ({ page }) => {
  const headerCount = await page.evaluate(() => {
    return document.querySelectorAll("#history-table thead th").length;
  });
  expect(headerCount).toBe(5);
});

// ── 8. Filter control IDs presence ───────────────────────────────────────────

test("structural: required filter control elements are present", async ({
  page,
}) => {
  // These IDs must exist — removing or renaming them is a breaking structural change
  const requiredIds = ["search", "status-filter"];
  for (const id of requiredIds) {
    const exists = await page.evaluate(
      (elemId) => document.getElementById(elemId) !== null,
      id
    );
    expect(exists, `Expected element with id="${id}" to exist`).toBe(true);
  }
});

// ── 9. Pagination control IDs presence ───────────────────────────────────────

test("structural: required pagination control elements are present", async ({
  page,
}) => {
  const requiredIds = ["prev-btn", "next-btn", "page-info"];
  for (const id of requiredIds) {
    const exists = await page.evaluate(
      (elemId) => document.getElementById(elemId) !== null,
      id
    );
    expect(exists, `Expected element with id="${id}" to exist`).toBe(true);
  }
});

// ── 9b. Paginated page pagination controls ───────────────────────────────────

test("structural: paginated page exposes prev/next and page meta", async ({
  page,
}) => {
  await page.goto("/payment-history-paginated.html");
  await page.waitForLoadState("domcontentloaded");
  await page.waitForTimeout(400);

  // The pagination container must be present and be a navigation landmark
  const container = page.locator(
    '.pagination-bar, [role="navigation"][aria-label*="pagination" i]'
  );
  await expect(container.first()).toBeVisible();

  // Prev / Next buttons and the page indicator must exist
  for (const id of ["prev-btn", "next-btn", "page-meta"]) {
    await expect(
      page.locator(`#${id}`),
      `Expected element with id="${id}" to exist on the paginated page`
    ).toHaveCount(1);
  }

  // Prev/Next must be keyboard-focusable buttons
  await expect(page.locator("#prev-btn")).toHaveJSProperty("tagName", "BUTTON");
  await expect(page.locator("#next-btn")).toHaveJSProperty("tagName", "BUTTON");

  // Page indicator should display the current page and total
  await expect(page.locator("#page-meta")).toContainText(/page/i);
});

// ── 10. State elements are present (hidden by default) ───────────────────────

test("structural: empty-state and error-state elements are present", async ({
  page,
}) => {
  for (const id of ["empty-state", "error-state"]) {
    const exists = await page.evaluate(
      (elemId) => document.getElementById(elemId) !== null,
      id
    );
    expect(
      exists,
      `Expected element with id="${id}" to be present in the DOM`
    ).toBe(true);
  }
});

// ── 11. Virtual scrolling with a large dataset (issue #1695) ─────────────────

/**
 * Build a deterministic dataset of `count` payment orders. Each order has a
 * unique, predictable ID ("ORDER_00001" …) so tests can assert on exact rows.
 */
function buildLargeDataset(count: number) {
  const orders = [];
  for (let i = 1; i <= count; i++) {
    const padded = String(i).padStart(5, "0");
    orders.push({
      id: `ORDER_${padded}`,
      txHash: `tx_${padded}`,
      amount: (i * 1.25).toFixed(2),
      asset: "XLM",
      status: i % 3 === 0 ? "failed" : "completed",
      timestamp: 1736935200 - i * 60,
      memo: `Payment #${i}`,
    });
  }
  return orders;
}

/**
 * Load the payment history page with a 10 000-item dataset injected before the
 * page scripts run, so the virtual list is initialised against the large list.
 */
async function loadLargeDataset(page: Page, count = 10_000): Promise<void> {
  const orders = buildLargeDataset(count);
  await page.addInitScript((data) => {
    (window as any).LUMENFLOW_MOCK_MODE = true;
    (window as any).LUMENFLOW_CONTRACT_ID = "";
    (window as any).__LUMENFLOW_MOCK_ORDERS__ = data;
  }, orders);
  await page.goto(PAGE_URL);
  await page.waitForLoadState("domcontentloaded");
  await page.waitForTimeout(400);
}

test("virtual list: DOM row count stays bounded for 10 000 items", async ({
  page,
}) => {
  await loadLargeDataset(page, 10_000);

  await page.waitForFunction(() => {
    const tbody = document.querySelector("#table-body");
    return !!tbody && tbody.querySelectorAll("tr").length > 0;
  }, { timeout: 10_000 });

  const renderedRows = await page.evaluate(() => {
    const tbody = document.querySelector("#table-body");
    return tbody ? tbody.querySelectorAll("tr").length : 0;
  });

  // Virtual scrolling must render only a small window of rows, not all 10 000.
  expect(renderedRows).toBeGreaterThan(0);
  expect(renderedRows).toBeLessThan(200);
});

test("virtual list: scrolling to record #500 renders the correct data", async ({
  page,
}) => {
  await loadLargeDataset(page, 10_000);

  await page.waitForFunction(() => {
    const tbody = document.querySelector("#table-body");
    return !!tbody && tbody.querySelectorAll("tr").length > 0;
  }, { timeout: 10_000 });

  // Scroll the virtual list container so that record #500 is in view.
  await page.evaluate(() => {
    const scroller =
      document.querySelector<HTMLElement>("#table-scroll") ??
      document.querySelector<HTMLElement>(".table-scroll") ??
      document.querySelector<HTMLElement>("#table-body")?.parentElement ??
      null;
    const rowHeight = 48;
    const targetIndex = 499; // 0-based index of record #500
    if (scroller) {
      scroller.scrollTop = targetIndex * rowHeight;
      scroller.dispatchEvent(new Event("scroll", { bubbles: true }));
    }
  });

  await page.waitForTimeout(200);

  // The row for ORDER_00500 must now be present in the DOM with correct data.
  const rowText = await page.evaluate(() => {
    const rows = Array.from(
      document.querySelectorAll<HTMLElement>("#table-body tr")
    );
    const match = rows.find((r) => r.textContent?.includes("ORDER_00500"));
    return match ? match.textContent ?? "" : "";
  });

  expect(rowText).toContain("ORDER_00500");
  expect(rowText).toContain("Payment #500");
});

test("virtual list: keyboard Up/Down navigation moves the active row", async ({
  page,
}) => {
  await loadLargeDataset(page, 10_000);

  await page.waitForFunction(() => {
    const tbody = document.querySelector("#table-body");
    return !!tbody && tbody.querySelectorAll("tr").length > 0;
  }, { timeout: 10_000 });

  // Focus the virtual list so keyboard events are handled.
  await page.evaluate(() => {
    const target =
      document.querySelector<HTMLElement>("#table-body") ??
      document.querySelector<HTMLElement>("#history-table");
    target?.focus();
  });

  // Move down twice, then up once.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowUp");

  const activeRow = await page.evaluate(() => {
    const active = document.querySelector<HTMLElement>(
      "#table-body tr[aria-selected='true'], #table-body tr.active, #table-body tr[data-active='true']"
    );
    return active ? active.textContent ?? "" : "";
  });

  // After Down, Down, Up the second row should be active.
  expect(activeRow).toContain("ORDER_00002");
});
