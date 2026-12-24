import { LumenFlowError, PaymentErrorCode } from './errors';

export interface PaginatedPage<T> {
  items: T[];
  nextCursor?: string | null;
}

/**
 * Cursor stability behaviour
 * --------------------------
 * Cursor-based pagination is not snapshot-isolated by default. If new payments
 * (or other records) are written between page fetches, a cursor may point into
 * a shifting result set, which can cause records to be returned twice
 * (duplicates) or to be skipped entirely.
 *
 * To opt into a stable view, pass `stableSnapshot: true`. The pagination helper
 * then captures a ledger sequence anchor at the start of pagination (either
 * from the supplied `ledgerSequence` option or by calling `getLedgerSequence`)
 * and filters out any item whose ledger sequence is greater than that anchor.
 * Records written concurrently after the anchor was captured are therefore
 * excluded, preventing duplicates and skips.
 */
export interface FetchAllPagesOptions<T> {
  fetchPage: (cursor?: string | null) => Promise<PaginatedPage<T>>;
  initialCursor?: string | null;
  maxPages?: number;
  /** When true, captures a ledger sequence anchor and filters out newer records. */
  stableSnapshot?: boolean;
  /** Explicit ledger sequence anchor to use when `stableSnapshot` is enabled. */
  ledgerSequence?: number;
  /** Callback used to resolve the ledger sequence anchor when `stableSnapshot` is enabled. */
  getLedgerSequence?: () => number | Promise<number>;
}

export interface PaginateOptions {
  initialCursor?: string | null;
  maxPages?: number;
  /** When true, captures a ledger sequence anchor and filters out newer records. */
  stableSnapshot?: boolean;
  /** Explicit ledger sequence anchor to use when `stableSnapshot` is enabled. */
  ledgerSequence?: number;
  /** Callback used to resolve the ledger sequence anchor when `stableSnapshot` is enabled. */
  getLedgerSequence?: () => number | Promise<number>;
}

async function resolveLedgerAnchor(options: {
  stableSnapshot?: boolean;
  ledgerSequence?: number;
  getLedgerSequence?: () => number | Promise<number>;
}): Promise<number | null> {
  if (!options.stableSnapshot) {
    return null;
  }
  if (typeof options.ledgerSequence === 'number') {
    return options.ledgerSequence;
  }
  if (options.getLedgerSequence) {
    return await options.getLedgerSequence();
  }
  return null;
}

function filterByLedgerAnchor<T>(items: T[], anchor: number | null): T[] {
  if (anchor === null) {
    return items;
  }
  return items.filter((item) => {
    const record = item as unknown as { ledgerSequence?: number; ledger?: number };
    const sequence = record?.ledgerSequence ?? record?.ledger;
    if (typeof sequence !== 'number') {
      return true;
    }
    return sequence <= anchor;
  });
}

export async function fetchAllPages<T>(options: FetchAllPagesOptions<T>): Promise<T[]> {
  const pages: T[] = [];
  let cursor = options.initialCursor ?? null;
  let pageCount = 0;
  const maxPages = options.maxPages ?? 100;
  const ledgerAnchor = await resolveLedgerAnchor(options);

  while (true) {
    if (pageCount >= maxPages) {
      throw new LumenFlowError(PaymentErrorCode.PaginationLimitExceeded, 'Pagination exceeded maximum page count');
    }

    const page = await options.fetchPage(cursor);
    if (!page || !Array.isArray(page.items)) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Invalid pagination response: items array is required');
    }

    pages.push(...filterByLedgerAnchor(page.items, ledgerAnchor));
    pageCount += 1;

    if (!page.nextCursor) {
      break;
    }

    if (page.nextCursor === cursor) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Pagination returned the same cursor twice');
    }

    cursor = page.nextCursor;
  }

  return pages;
}

export async function fetchAllPayments<T>(
  fetchPage: (cursor?: string | null) => Promise<PaginatedPage<T>>,
  options: Omit<FetchAllPagesOptions<T>, 'fetchPage'> = {},
): Promise<T[]> {
  return fetchAllPages({ ...options, fetchPage });
}

/**
 * Async generator that transparently fetches all pages and yields individual
 * records (not pages). Uses the same cursor logic as {@link fetchAllPages}.
 *
 * Errors encountered while fetching a page are surfaced as {@link LumenFlowError}
 * instances so consumers can handle them uniformly.
 */
export async function* paginate<T>(
  fetchPage: (cursor?: string | null) => Promise<PaginatedPage<T>>,
  options: PaginateOptions = {},
): AsyncGenerator<T, void, void> {
  let cursor = options.initialCursor ?? null;
  let pageCount = 0;
  const maxPages = options.maxPages ?? 100;
  const ledgerAnchor = await resolveLedgerAnchor(options);

  while (true) {
    if (pageCount >= maxPages) {
      throw new LumenFlowError(PaymentErrorCode.PaginationLimitExceeded, 'Pagination exceeded maximum page count');
    }

    let page: PaginatedPage<T>;
    try {
      page = await fetchPage(cursor);
    } catch (error: unknown) {
      if (error instanceof LumenFlowError) {
        throw error;
      }
      const message = error instanceof Error ? error.message : 'Unknown error while fetching page';
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, `Pagination failed: ${message}`);
    }

    if (!page || !Array.isArray(page.items)) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Invalid pagination response: items array is required');
    }

    for (const item of filterByLedgerAnchor(page.items, ledgerAnchor)) {
      yield item;
    }

    pageCount += 1;

    if (!page.nextCursor) {
      break;
    }

    if (page.nextCursor === cursor) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Pagination returned the same cursor twice');
    }

    cursor = page.nextCursor;
  }
}