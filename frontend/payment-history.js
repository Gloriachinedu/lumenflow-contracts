  // DATA: PII - see docs/data-classification.md
  // ── Mock data (replace with contract call) ─────────────────────────────────
  const MOCK_PAYMENTS = [
    { order_id: 'ORDER_001', merchant_address: 'GDUT...XZ1A', amount: 1000, status: 'Completed',          paid_at: '2026-06-01' },
    { order_id: 'ORDER_002', merchant_address: 'GCMR...Y9KP', amount: 4500, status: 'PartiallyRefunded',  paid_at: '2026-06-05' },
    { order_id: 'ORDER_003', merchant_address: 'GDUT...XZ1A', amount: 750,  status: 'Completed',          paid_at: '2026-06-08' },
    { order_id: 'ORDER_004', merchant_address: 'GCMR...Y9KP', amount: 200,  status: 'FullyRefunded',      paid_at: '2026-06-10' },
    { order_id: 'ORDER_005', merchant_address: 'GDUT...XZ1A', amount: 3200, status: 'Completed',          paid_at: '2026-06-12' },
    { order_id: 'ORDER_006', merchant_address: 'GCMR...Y9KP', amount: 600,  status: 'Completed',          paid_at: '2026-06-14' },
    { order_id: 'ORDER_007', merchant_address: 'GDUT...XZ1A', amount: 980,  status: 'PartiallyRefunded',  paid_at: '2026-06-15' },
    { order_id: 'ORDER_008', merchant_address: 'GCMR...Y9KP', amount: 120,  status: 'Completed',          paid_at: '2026-06-17' },
    { order_id: 'ORDER_009', merchant_address: 'GDUT...XZ1A', amount: 8750, status: 'Completed',          paid_at: '2026-06-18' },
    { order_id: 'ORDER_010', merchant_address: 'GCMR...Y9KP', amount: 310,  status: 'FullyRefunded',      paid_at: '2026-06-20' },
    { order_id: 'ORDER_011', merchant_address: 'GDUT...XZ1A', amount: 2200, status: 'Completed',          paid_at: '2026-06-21' },
    { order_id: 'ORDER_012', merchant_address: 'GCMR...Y9KP', amount: 540,  status: 'Completed',          paid_at: '2026-06-23' },
  ];

  const DEFAULT_PAGE_SIZE = 5;
  let pageSize = DEFAULT_PAGE_SIZE;
  let currentPage = 1;
  let sortField = 'paid_at';
  let sortAsc = false;
  let filtered = [...MOCK_PAYMENTS];

  // ── Virtual scrolling state ────────────────────────────────────────────────
  // Only the rows/cards intersecting the viewport (plus a small overscan
  // buffer) are mounted in the DOM, so node count stays constant regardless
  // of how many payments are in the list.
  const VIRTUAL_ROW_HEIGHT = 48;
  const VIRTUAL_CARD_HEIGHT = 148;
  const VIRTUAL_OVERSCAN = 5;
  const VIRTUAL_THRESHOLD = 50;

  let sortedRecords = [];
  let virtualTable = null;
  let virtualCards = null;
  let activeRowIndex = -1;
  let tableScrollHandler = null;
  let cardsScrollHandler = null;

  // ── Cursor-based pagination state ──────────────────────────────────────────
  // cursorStack holds the cursor used to fetch each page. Index 0 is always
  // null (first page). The cursor at index i is the "before" cursor for page i+1.
  let cursorStack = [null];
  let hasPrev = false;
  let hasNext = false;
  let totalRecords = 0;

  // ── URL helpers ────────────────────────────────────────────────────────────
  // Sort field, sort direction and status filter live in the query string, so
  // a filtered view can be bookmarked, shared and restored on reload (issue
  // #1733). Pagination keeps using the same mechanism with `cursor`/`limit`.
  const SORT_FIELDS = ['order_id', 'merchant_address', 'amount', 'status', 'paid_at'];

  function readUrlState() {
    const params = new URLSearchParams(window.location.search);
    const cursor = params.get('cursor');
    const limit = parseInt(params.get('limit'), 10);
    if (!isNaN(limit) && limit > 0) {
      pageSize = limit;
    }

    const sort = params.get('sort');
    if (SORT_FIELDS.includes(sort)) {
      sortField = sort;
    }

    const dir = params.get('dir');
    if (dir === 'asc' || dir === 'desc') {
      sortAsc = dir === 'asc';
    }

    const status = params.get('status');
    const statusSelect = document.getElementById('status-filter');
    if (statusSelect) {
      statusSelect.value = status || '';
    }

    return cursor || null;
  }

  function writeUrlState(cursor, { replace = false } = {}) {
    const params = new URLSearchParams(window.location.search);
    if (cursor) {
      params.set('cursor', cursor);
    } else {
      params.delete('cursor');
    }
    params.set('limit', String(pageSize));

    params.set('sort', sortField);
    params.set('dir', sortAsc ? 'asc' : 'desc');

    const statusSelect = document.getElementById('status-filter');
    const status = statusSelect ? statusSelect.value : '';
    if (status) {
      params.set('status', status);
    } else {
      params.delete('status');
    }

    const qs = params.toString();
    const url = window.location.pathname + (qs ? '?' + qs : '');
    if (replace) {
      history.replaceState({ cursor, sortField, sortAsc }, '', url);
    } else {
      history.pushState({ cursor, sortField, sortAsc }, '', url);
    }
  }

  function currentCursor() {
    return cursorStack[cursorStack.length - 1];
  }

  /**
   * Applies the current sort state to the column headers.
   */
  function syncSortIndicators() {
    const headers = ['order_id', 'merchant_address', 'amount', 'status', 'paid_at'];
    const ths = document.querySelectorAll('thead th');

    ths.forEach(th => {
      th.classList.remove('active');
      th.setAttribute('aria-sort', 'none');
      const icon = th.querySelector('.sort-icon');
      if (icon) icon.textContent = '↕';
    });

    const idx = headers.indexOf(sortField);
    if (idx === -1 || !ths[idx]) return;

    ths[idx].classList.add('active');
    ths[idx].setAttribute('aria-sort', sortAsc ? 'ascending' : 'descending');
    const icon = ths[idx].querySelector('.sort-icon');
    if (icon) icon.textContent = sortAsc ? '↑' : '↓';
  }

  /**
   * Rebuilds the visible records from the status filter. The search box is a
   * transient input and is deliberately not part of the URL.
   */
  function filterByStatus(status) {
    filtered = status
      ? MOCK_PAYMENTS.filter(p => p.status === status)
      : [...MOCK_PAYMENTS];
  }

  // ── Filtering ──────────────────────────────────────────────────────────────
  function applyFilters() {
    const search = document.getElementById('search').value.trim().toLowerCase();
    const status = document.getElementById('status-filter').value;

    filtered = MOCK_PAYMENTS.filter(p => {
      const matchSearch = !search || p.order_id.toLowerCase().includes(search) ||
                          p.merchant_address.toLowerCase().includes(search);
      const matchStatus = !status || p.status === status;
      return matchSearch && matchStatus;
    });

    currentPage = 1;
    cursorStack = [null];
    // Typing in the search box fires on every keystroke, so the filter state
    // replaces the current entry instead of flooding the back button.
    writeUrlState(null, { replace: true });
    sortAndRender();
  }

  function resetFilters() {
    document.getElementById('search').value = '';
    document.getElementById('status-filter').value = '';
    filtered = [...MOCK_PAYMENTS];
    currentPage = 1;
    cursorStack = [null];
    writeUrlState(null, { replace: true });
    sortAndRender();
  }

  // ── Sorting ────────────────────────────────────────────────────────────────
  function sortBy(field) {
    if (sortField === field) {
      sortAsc = !sortAsc;
    } else {
      sortField = field;
      sortAsc = true;
    }
    syncSortIndicators();
    writeUrlState(currentCursor(), { replace: true });
    sortAndRender();
  }

  function sortAndRender() {
    sortedRecords = [...filtered].sort((a, b) => {
      const av = a[sortField], bv = b[sortField];
      if (av < bv) return sortAsc ? -1 : 1;
      if (av > bv) return sortAsc ? 1 : -1;
      return 0;
    });
    renderPage(sortedRecords);
  }

  // ── Data loading (cursor-based) ────────────────────────────────────────────
  // Replace the mock slice with a contract/backend call that accepts a cursor
  // and returns { records, has_prev, has_next, total }.
  function fetchPage(cursor) {
    const sorted = [...filtered].sort((a, b) => {
      const av = a[sortField], bv = b[sortField];
      if (av < bv) return sortAsc ? -1 : 1;
      if (av > bv) return sortAsc ? 1 : -1;
      return 0;
    });
    const start = cursor ? parseInt(cursor, 10) : 0;
    const records = sorted.slice(start, start + pageSize);
    const nextStart = start + pageSize;
    return {
      records,
      has_prev: start > 0,
      has_next: nextStart < sorted.length,
      total: sorted.length,
      next_cursor: nextStart < sorted.length ? String(nextStart) : null,
    };
  }

  function loadPage(cursor) {
    const result = fetchPage(cursor);
    hasPrev = result.has_prev;
    hasNext = result.has_next;
    totalRecords = result.total;
    renderPage(result.records);
  }

  // ── Rendering ──────────────────────────────────────────────────────────────
  function statusBadge(status) {
    const map = {
      Completed:          ['badge-completed',      'Completed'],
      PartiallyRefunded:  ['badge-partial',         'Partial Refund'],
      FullyRefunded:      ['badge-fully-refunded',  'Fully Refunded'],
    };
    const [cls, label] = map[status] || ['', status];
    const span = document.createElement('span');
    span.className = cls ? `badge ${cls}` : 'badge';
    span.textContent = label;
    return span;
  }

  function buildTableRow(p, index) {
    const tr = document.createElement('tr');
    tr.dataset.index = String(index);
    tr.tabIndex = -1;

    const orderTd = document.createElement('td');
    const orderSpan = document.createElement('span');
    orderSpan.className = 'order-id';
    orderSpan.textContent = p.order_id;
    orderTd.appendChild(orderSpan);
    tr.appendChild(orderTd);

    const merchantTd = document.createElement('td');
    merchantTd.textContent = p.merchant_address;
    tr.appendChild(merchantTd);

    const amountTd = document.createElement('td');
    amountTd.className = 'amount';
    amountTd.textContent = `${p.amount.toLocaleString()} XLM`;
    tr.appendChild(amountTd);

    const statusTd = document.createElement('td');
    statusTd.appendChild(statusBadge(p.status));
    tr.appendChild(statusTd);

    const dateTd = document.createElement('td');
    dateTd.textContent = p.paid_at;
    tr.appendChild(dateTd);

    return tr;
  }

  function buildPaymentCard(p, index) {
    const card = document.createElement('div');
    card.className = 'payment-card';
    card.dataset.index = String(index);
    card.tabIndex = -1;

    const header = document.createElement('div');
    header.className = 'card-header';
    const cardOrderId = document.createElement('span');
    cardOrderId.className = 'card-order-id';
    cardOrderId.textContent = p.order_id;
    const cardAmount = document.createElement('span');
    cardAmount.className = 'card-amount';
    cardAmount.textContent = `${p.amount.toLocaleString()} XLM`;
    header.appendChild(cardOrderId);
    header.appendChild(cardAmount);
    card.appendChild(header);

    const merchantRow = document.createElement('div');
    merchantRow.className = 'card-row';
    const merchantLabel = document.createElement('span');
    merchantLabel.className = 'card-label';
    merchantLabel.textContent = 'Merchant';
    const merchantValue = document.createElement('span');
    merchantValue.textContent = p.merchant_address;
    merchantRow.appendChild(merchantLabel);
    merchantRow.appendChild(merchantValue);
    card.appendChild(merchantRow);

    const statusRow = document.createElement('div');
    statusRow.className = 'card-row';
    const statusLabel = document.createElement('span');
    statusLabel.className = 'card-label';
    statusLabel.textContent = 'Status';
    const statusValue = document.createElement('span');
    statusValue.appendChild(statusBadge(p.status));
    statusRow.appendChild(statusLabel);
    statusRow.appendChild(statusValue);
    card.appendChild(statusRow);

    const dateRow = document.createElement('div');
    dateRow.className = 'card-row';
    const dateLabel = document.createElement('span');
    dateLabel.className = 'card-label';
    dateLabel.textContent = 'Date';
    const dateValue = document.createElement('span');
    dateValue.textContent = p.paid_at;
    dateRow.appendChild(dateLabel);
    dateRow.appendChild(dateValue);
    card.appendChild(dateRow);

    return card;
  }

  // ── Virtual list ───────────────────────────────────────────────────────────
  // Mounts only the rows/cards that intersect the scroll viewport (plus an
  // overscan buffer). Spacer elements preserve the full scroll height so the
  // scrollbar reflects the entire dataset.
  function createVirtualList({ container, content, itemHeight, overscan, buildItem, onKeyDown }) {
    let items = [];
    let startIndex = -1;
    let endIndex = -1;
    let rafId = null;

    function getViewport() {
      return container;
    }

    function getScrollTop() {
      return container.scrollTop;
    }

    function getViewportHeight() {
      return container.clientHeight || 600;
    }

    function renderRange(force) {
      const total = items.length;
      const scrollTop = getScrollTop();
      const viewportHeight = getViewportHeight();
      const firstVisible = Math.floor(scrollTop / itemHeight);
      const visibleCount = Math.ceil(viewportHeight / itemHeight) + 1;
      const newStart = Math.max(0, firstVisible - overscan);
      const newEnd = Math.min(total, firstVisible + visibleCount + overscan);

      if (!force && newStart === startIndex && newEnd === endIndex) return;
      startIndex = newStart;
      endIndex = newEnd;

      const topSpacer = document.createElement('div');
      topSpacer.className = 'virtual-spacer';
      topSpacer.style.height = `${newStart * itemHeight}px`;
      topSpacer.setAttribute('aria-hidden', 'true');

      const bottomSpacer = document.createElement('div');
      bottomSpacer.className = 'virtual-spacer';
      bottomSpacer.style.height = `${Math.max(0, total - newEnd) * itemHeight}px`;
      bottomSpacer.setAttribute('aria-hidden', 'true');

      const fragment = document.createDocumentFragment();
      fragment.appendChild(topSpacer);
      for (let i = newStart; i < newEnd; i++) {
        fragment.appendChild(buildItem(items[i], i));
      }
      fragment.appendChild(bottomSpacer);
      content.replaceChildren(fragment);
    }

    function scheduleRender() {
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        renderRange(false);
      });
    }

    function setItems(nextItems) {
      items = nextItems;
      startIndex = -1;
      endIndex = -1;
      renderRange(true);
    }

    function scrollToIndex(index) {
      const total = items.length;
      if (total === 0) return;
      const clamped = Math.max(0, Math.min(total - 1, index));
      const itemTop = clamped * itemHeight;
      const itemBottom = itemTop + itemHeight;
      const scrollTop = getScrollTop();
      const viewportHeight = getViewportHeight();
      if (itemTop < scrollTop) {
        container.scrollTop = itemTop;
      } else if (itemBottom > scrollTop + viewportHeight) {
        container.scrollTop = itemBottom - viewportHeight;
      }
      renderRange(true);
    }

    function focusIndex(index) {
      const total = items.length;
      if (total === 0) return;
      const clamped = Math.max(0, Math.min(total - 1, index));
      scrollToIndex(clamped);
      const el = content.querySelector(`[data-index="${clamped}"]`);
      if (el) {
        el.focus({ preventScroll: true });
      }
    }

    function handleKeyDown(e) {
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      const total = items.length;
      if (total === 0) return;
      e.preventDefault();
      const current = activeRowIndex >= 0 ? activeRowIndex : 0;
      const next = e.key === 'ArrowDown'
        ? Math.min(total - 1, current + 1)
        : Math.max(0, current - 1);
      activeRowIndex = next;
      focusIndex(next);
    }

    container.addEventListener('scroll', scheduleRender, { passive: true });
    container.addEventListener('keydown', handleKeyDown);
    if (onKeyDown) container.addEventListener('keydown', onKeyDown);

    return {
      setItems,
      renderRange,
      scrollToIndex,
      focusIndex,
      getStartIndex: () => startIndex,
      getEndIndex: () => endIndex,
      destroy() {
        container.removeEventListener('scroll', scheduleRender);
        container.removeEventListener('keydown', handleKeyDown);
        if (onKeyDown) container.removeEventListener('keydown', onKeyDown);
        if (rafId !== null) window.cancelAnimationFrame(rafId);
      },
    };
  }

  function ensureVirtualLists() {
    if (virtualTable) return;
    const tableWrapper = document.getElementById('table-wrapper');
    const tbody = document.getElementById('table-body');
    const cardsList = document.getElementById('cards-list');

    if (tableWrapper && tbody) {
      virtualTable = createVirtualList({
        container: tableWrapper,
        content: tbody,
        itemHeight: VIRTUAL_ROW_HEIGHT,
        overscan: VIRTUAL_OVERSCAN,
        buildItem: buildTableRow,
      });
    }
    if (cardsList) {
      virtualCards = createVirtualList({
        container: cardsList,
        content: cardsList,
        itemHeight: VIRTUAL_CARD_HEIGHT,
        overscan: VIRTUAL_OVERSCAN,
        buildItem: buildPaymentCard,
      });
    }
  }

  function renderPage(page) {
    ensureVirtualLists();
    const tbody = document.getElementById('table-body');
    const cardsList = document.getElementById('cards-list');
    tbody.setAttribute('aria-busy', 'false');
    cardsList.setAttribute('aria-busy', 'false');

    activeRowIndex = -1;

    if (page.length === 0) {
      tbody.replaceChildren();
      const tr = document.createElement('tr');
      const td = document.createElement('td');
      td.colSpan = 5;
      td.className = 'empty';
      td.textContent = 'No payments found.';
      tr.appendChild(td);
      tbody.appendChild(tr);

      cardsList.replaceChildren();
      const empty = document.createElement('div');
      empty.className = 'empty';
      empty.textContent = 'No payments found.';
      cardsList.appendChild(empty);
    } else if (page.length > VIRTUAL_THRESHOLD && virtualTable && virtualCards) {
      virtualTable.setItems(page);
      virtualCards.setItems(page);
    } else {
      // Small lists: render directly, no virtualization overhead.
      tbody.replaceChildren();
      page.forEach((p, i) => tbody.appendChild(buildTableRow(p, i)));
      cardsList.replaceChildren();
      page.forEach((p, i) => cardsList.appendChild(buildPaymentCard(p, i)));
    }

    // Empty state
    toggleEmptyState(sortedRecords.length === 0);

    // Pagination controls
    const pageInfo = document.getElementById('page-info');
    pageInfo.textContent = totalRecords === 0
      ? 'No results'
      : `Page ${currentPage} (${totalRecords} records)`;

    const prevBtn = document.getElementById('prev-btn');
    const nextBtn = document.getElementById('next-btn');
    prevBtn.disabled = !hasPrev;
    nextBtn.disabled = !hasNext;
    prevBtn.setAttribute('aria-disabled', String(!hasPrev));
    nextBtn.setAttribute('aria-disabled', String(!hasNext));
  }

  // ── Empty state ────────────────────────────────────────────────────────────
  function toggleEmptyState(isEmpty) {
    const emptyState = document.getElementById('empty-state');
    const tableWrapper = document.getElementById('table-wrapper');
    const cardsList = document.getElementById('cards-list');
    const pagination = document.getElementById('pagination');
    if (!emptyState) return;

    emptyState.hidden = !isEmpty;
    if (tableWrapper) tableWrapper.hidden = isEmpty;
    if (cardsList) cardsList.hidden = isEmpty;
    if (pagination) pagination.hidden = isEmpty;
  }

  // ── Pagination ─────────────────────────────────────────────────────────────
  function prevPage() {
    if (!hasPrev || cursorStack.length <= 1) return;
    cursorStack.pop();
    currentPage = Math.max(1, currentPage - 1);
    const cursor = cursorStack[cursorStack.length - 1];
    writeUrlState(cursor);
    loadPage(cursor);
  }

  function nextPage() {
    if (!hasNext) return;
    const result = fetchPage(cursorStack[cursorStack.length - 1]);
    if (!result.next_cursor) return;
    cursorStack.push(result.next_cursor);
    currentPage++;
    writeUrlState(result.next_cursor);
    loadPage(result.next_cursor);
  }

  function changePageSize(newSize) {
    const size = parseInt(newSize, 10);
    if (isNaN(size) || size <= 0) return;
    pageSize = size;
    currentPage = 1;
    cursorStack = [null];
    writeUrlState(null);
    loadPage(null);
  }

  // ── Init ───────────────────────────────────────────────────────────────────
  function init() {
    ensureVirtualLists();
    const initialCursor = readUrlState();
    syncSortIndicators();
    filterByStatus(document.getElementById('status-filter').value);
    if (initialCursor) {
      cursorStack = [null, initialCursor];
      currentPage = 2;
    } else {
      cursorStack = [null];
      currentPage = 1;
    }
    loadPage(initialCursor);
  }

  window.addEventListener('popstate', () => {
    const cursor = readUrlState();
    syncSortIndicators();
    filterByStatus(document.getElementById('status-filter').value);
    if (cursor) {
      cursorStack = [null, cursor];
      currentPage = 2;
    } else {
      cursorStack = [null];
      currentPage = 1;
    }
    loadPage(cursor);
  });

  // Expose a small API for tests / debugging (e.g. Playwright scroll checks).
  window.paymentHistory = {
    scrollToRecord(index) {
      if (virtualTable) virtualTable.scrollToIndex(index);
    },
    getMountedRowCount() {
      return document.querySelectorAll('#table-body tr').length;
    },
    getRecordCount() {
      return sortedRecords.length;
    },
  };

  init();
