import { validateAddress, validateAmount } from './validation.js';
import {
  DEMO_MODE, CONTRACT_ID, NETWORK,
  renderModeBanner, copyButtonHtml, initCopyButtons,
  formatTokenAmount, convertToXlm, getTokenMetadata, formatDate,
} from './lumenflow-shared.js';

// ── State Management ────────────────────────────────────────────────────────

const filters = {
  merchant_address: '',
  date_start: '',
  date_end: '',
  amount_min: '',
  amount_max: '',
  token: '',
  status: 'Any'
};

// ── Initialize from URL ─────────────────────────────────────────────────────

// Dates must be YYYY-MM-DD and parseable; buildFilterArg converts them to
// BigInt, which throws on anything else.
function isValidDateParam(value) {
  return /^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(Date.parse(value));
}

function initFromUrl() {
  const params = new URLSearchParams(window.location.search);
  inputBindings.forEach(({ id, key }) => {
    if (!params.has(key)) return;
    const value = params.get(key);
    const validator = filterValidators[id];
    if (validator) {
      const message = validator(value);
      showFilterError(id, message);
      if (message) return; // invalid URL params are dropped, never sent to the contract
    } else if ((key === 'date_start' || key === 'date_end') && value && !isValidDateParam(value)) {
      return;
    }
    filters[key] = value;
    document.getElementById(id).value = value;
  });
  renderActiveFilters();
  updateResults();
}

function updateUrl() {
  const params = new URLSearchParams();
  for (const key in filters) {
    if (filters[key] && filters[key] !== 'Any') params.set(key, filters[key]);
  }
  const newUrl = window.location.pathname + (params.toString() ? '?' + params.toString() : '');
  window.history.pushState({}, '', newUrl);
}

// ── Render Helpers ──────────────────────────────────────────────────────────

function renderActiveFilters() {
  const container = document.getElementById('active-filters');
  container.innerHTML = '';
  const labels = { merchant_address: 'Merchant: ', date_start: 'From ', date_end: 'To ', amount_min: 'Min ', amount_max: 'Max ', token: 'Token: ', status: 'Status: ' };
  for (const key in filters) {
    const val = filters[key];
    if (val && val !== 'Any') {
      const chip = document.createElement('div');
      chip.className = 'chip';
      const label = document.createElement('span');
      label.textContent = `${labels[key]}${val}`;
      const btn = document.createElement('button');
      btn.textContent = '\u00d7';
      btn.setAttribute('aria-label', `Remove filter ${labels[key]}${val}`);
      btn.addEventListener('click', () => removeFilter(key));
      chip.appendChild(label);
      chip.appendChild(btn);
      container.appendChild(chip);
    }
  }
}

function removeFilter(key) {
  filters[key] = key === 'status' ? 'Any' : '';
  const idMap = { merchant_address: 'merchant-address', date_start: 'date-start', date_end: 'date-end', amount_min: 'amount-min', amount_max: 'amount-max', token: 'token-selector', status: 'status-selector' };
  const el = document.getElementById(idMap[key]);
  if (el) el.value = filters[key];
  updateUrl();
  renderActiveFilters();
  updateResults();
}

// ── Status badge ────────────────────────────────────────────────────────────
const STATUS_MAP = {
  Completed:         { label: '✔ Completed',          cls: 'status-completed'         },
  PartiallyRefunded: { label: '↩ Partially Refunded', cls: 'status-partiallyrefunded' },
  FullyRefunded:     { label: '↩ Fully Refunded',     cls: 'status-fullyrefunded'     },
};
function statusBadgeHtml(status) {
  const entry = STATUS_MAP[status] || { label: status || 'Unknown', cls: 'status-unknown' };
  return `<span class="status-badge ${entry.cls}">${escapeHtml(entry.label)}</span>`;
}

// formatDate is imported from lumenflow-shared.js (Intl.DateTimeFormat, issue #1017)
// formatTokenAmount is imported from lumenflow-shared.js (Intl.NumberFormat, issue #1017)

// ── Mock data (demo mode) ───────────────────────────────────────────────────
const MOCK_DATA = [
  { paid_at: BigInt(Math.floor(Date.now()/1000) - 86400),  order_id: 'ORD-9921', merchant_address: 'GBXGQJWVLWOYHFLVTKWV5FGHA3LNYY2JQKM7OAJAUEQFU6LPCSEFVXON', amount: BigInt(1245000000), status: 'Completed',         merchant_verified: true  },
  { paid_at: BigInt(Math.floor(Date.now()/1000) - 172800), order_id: 'ORD-8832', merchant_address: 'GBXGQJWVLWOYHFLVTKWV5FGHA3LNYY2JQKM7OAJAUEQFU6LPCSEFVXON', amount: BigInt(120000000),  status: 'Completed',         merchant_verified: true  },
  { paid_at: BigInt(Math.floor(Date.now()/1000) - 259200), order_id: 'ORD-7712', merchant_address: 'GBXGQJWVLWOYHFLVTKWV5FGHA3LNYY2JQKM7OAJAUEQFU6LPCSEFVXON', amount: BigInt(159900000),  status: 'PartiallyRefunded', merchant_verified: false },
  { paid_at: BigInt(Math.floor(Date.now()/1000) - 604800), order_id: 'ORD-6601', merchant_address: 'GBXGQJWVLWOYHFLVTKWV5FGHA3LNYY2JQKM7OAJAUEQFU6LPCSEFVXON', amount: BigInt(99900000),   status: 'FullyRefunded',     merchant_verified: false },
];

// ── Soroban fetch ───────────────────────────────────────────────────────────
async function fetchFromContract(merchantAddress) {
  const { SorobanRpc, Contract, nativeToScVal, scValToNative } =
    await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');
  const server   = new SorobanRpc.Server(RPC_URL);
  const contract = new Contract(CONTRACT_ID);

  const filterArg = buildFilterArg(nativeToScVal);

  const result = await server.simulateTransaction(
    contract.call(
      'get_merchant_payment_history',
      nativeToScVal(merchantAddress, { type: 'address' }),
      nativeToScVal(null),           // cursor
      nativeToScVal(50, { type: 'u32' }), // limit
      filterArg,
      nativeToScVal('Date',       { type: 'symbol' }),
      nativeToScVal('Descending', { type: 'symbol' }),
    )
  );
  if (SorobanRpc.Api.isSimulationError(result)) {
    throw new Error(result.error || 'Contract call failed');
  }
  const page = scValToNative(result.result.retval);
  const payments = page.payments || [];

  // Enrich each payment with merchant verified status
  const uniqueAddresses = [...new Set(payments.map(p => p.merchant_address))];
  const verifiedMap = await fetchMerchantVerified(uniqueAddresses, { server, contract, nativeToScVal, scValToNative });
  return payments.map(p => ({
    ...p,
    merchant_verified: verifiedMap[p.merchant_address] ?? false,
  }));
}

// ── Batch-fetch merchant verified status ────────────────────────────────────
async function fetchMerchantVerified(addresses, { server, contract, nativeToScVal, scValToNative }) {
  const verifiedMap = {};
  await Promise.all(addresses.map(async (addr) => {
    try {
      const res = await server.simulateTransaction(
        contract.call('get_merchant', nativeToScVal(addr, { type: 'address' }))
      );
      if (!res.error && res.result) {
        const merchant = scValToNative(res.result.retval);
        verifiedMap[addr] = merchant.verified === true;
      } else {
        verifiedMap[addr] = false;
      }
    } catch {
      verifiedMap[addr] = false;
    }
  }));
  return verifiedMap;
}

function buildFilterArg(nativeToScVal) {
  const hasFilter = filters.date_start || filters.date_end || filters.amount_min || filters.amount_max || filters.token || filters.status !== 'Any';
  if (!hasFilter) return nativeToScVal(null);
  return nativeToScVal({
    date_start:  filters.date_start  ? BigInt(new Date(filters.date_start).getTime() / 1000)  : null,
    date_end:    filters.date_end    ? BigInt(new Date(filters.date_end).getTime()   / 1000)  : null,
    amount_min:  filters.amount_min  ? BigInt(Math.round(Number(filters.amount_min) * 1e7))  : null,
    amount_max:  filters.amount_max  ? BigInt(Math.round(Number(filters.amount_max) * 1e7))  : null,
    token:       filters.token       || null,
    status:      filters.status !== 'Any' ? filters.status : null,
  });
}

// ── Skeleton rows ────────────────────────────────────────────────────────────
const SKELETON_ROW_COUNT = 5;
const SKELETON_WIDTHS = [
  ['w-date', 'w-id', 'w-addr', 'w-amount', 'w-status'],
  ['w-date', 'w-id', 'w-addr', 'w-amount', 'w-status'],
  ['w-date', 'w-id', 'w-addr', 'w-amount', 'w-status'],
  ['w-date', 'w-id', 'w-addr', 'w-amount', 'w-status'],
  ['w-date', 'w-id', 'w-addr', 'w-amount', 'w-status'],
];

function renderSkeletonRows() {
  teardownVirtualScaffold();
  const body = document.getElementById('history-body');
  body.innerHTML = '';
  body.className = 'skeleton-body';
  for (let i = 0; i < SKELETON_ROW_COUNT; i++) {
    const tr = document.createElement('tr');
    // aria-busy and aria-hidden keep skeleton rows out of AT reading order
    tr.setAttribute('aria-busy', 'true');
    tr.setAttribute('aria-hidden', 'true');
    SKELETON_WIDTHS[i].forEach(cls => {
      const td = document.createElement('td');
      const span = document.createElement('span');
      span.className = `skeleton-cell ${cls}`;
      td.appendChild(span);
      tr.appendChild(td);
    });
    body.appendChild(tr);
  }
}

// ── UI state helpers ────────────────────────────────────────────────────────
function showLoading() {
  // Hide prose loading indicator — skeletons inside the table give visual feedback
  document.getElementById('loading-state').style.display = 'none';
  document.getElementById('error-state').style.display   = 'none';
  document.getElementById('history-table').style.display = '';
  document.getElementById('empty-state').style.display   = 'none';
  renderSkeletonRows();
}
function showError(msg) {
  document.getElementById('loading-state').style.display = 'none';
  document.getElementById('error-state').style.display   = 'block';
  document.getElementById('error-msg').textContent       = msg;
  document.getElementById('history-table').style.display = 'none';
  document.getElementById('empty-state').style.display   = 'none';
  // Clear skeleton rows so they are not present in the DOM while error shows
  teardownVirtualScaffold();
  const body = document.getElementById('history-body');
  body.innerHTML = '';
  body.className = '';
}
function showTable() {
  document.getElementById('loading-state').style.display = 'none';
  document.getElementById('error-state').style.display   = 'none';
  document.getElementById('history-table').style.display = '';
  // skeleton rows are cleared by renderRows()
}

// ── Virtual scrolling ───────────────────────────────────────────────────────
// Only the rows inside the viewport (plus a small overscan buffer) are ever
// mounted in the DOM, so node count stays constant regardless of list size.
const VIRTUAL_ROW_HEIGHT = 48;
const VIRTUAL_OVERSCAN   = 5;

const virtualState = {
  payments: [],
  currencyMode: 'native',
  start: 0,
  end: 0,
  activeIndex: -1,
  scrollEl: null,
  spacer: null,
  rowsEl: null,
  rafId: 0,
};

function getCurrencyMode() {
  const toggle = document.getElementById('currency-display-toggle');
  return toggle ? toggle.value : 'native';
}

function ensureVirtualScaffold() {
  const body = document.getElementById('history-body');
  if (!body) return null;
  if (virtualState.scrollEl && virtualState.scrollEl.isConnected) {
    return virtualState.scrollEl;
  }

  // The table body becomes a fixed-height scroll container. A spacer row
  // reserves the full scroll height and the rows container holds only the
  // currently visible window of <tr> elements.
  body.innerHTML = '';
  body.className = 'virtual-body';

  const scrollEl = document.createElement('div');
  scrollEl.className = 'virtual-scroll';
  scrollEl.tabIndex = 0;
  scrollEl.setAttribute('role', 'region');
  scrollEl.setAttribute('aria-label', 'Payment history list');

  const spacer = document.createElement('div');
  spacer.className = 'virtual-spacer';

  const rowsEl = document.createElement('div');
  rowsEl.className = 'virtual-rows';
  rowsEl.setAttribute('role', 'rowgroup');

  scrollEl.appendChild(spacer);
  scrollEl.appendChild(rowsEl);
  body.appendChild(scrollEl);

  scrollEl.addEventListener('scroll', () => scheduleVirtualRender(), { passive: true });
  scrollEl.addEventListener('keydown', handleVirtualKeydown);

  virtualState.scrollEl = scrollEl;
  virtualState.spacer   = spacer;
  virtualState.rowsEl   = rowsEl;
  return scrollEl;
}

function teardownVirtualScaffold() {
  if (virtualState.rafId) {
    cancelAnimationFrame(virtualState.rafId);
    virtualState.rafId = 0;
  }
  virtualState.scrollEl = null;
  virtualState.spacer   = null;
  virtualState.rowsEl   = null;
  virtualState.start    = 0;
  virtualState.end      = 0;
  virtualState.activeIndex = -1;
}

function scheduleVirtualRender() {
  if (virtualState.rafId) return;
  virtualState.rafId = requestAnimationFrame(() => {
    virtualState.rafId = 0;
    renderVirtualWindow();
  });
}

function buildPaymentRow(p, index) {
  const currencyMode = virtualState.currencyMode;
  const amountDisplay = currencyMode === 'xlm'
    ? convertToXlm(p.amount, p.token)
    : formatTokenAmount(p.amount, p.token);
  const tr = document.createElement('tr');
  tr.className = 'virtual-row';
  tr.dataset.index = String(index);
  tr.style.height = `${VIRTUAL_ROW_HEIGHT}px`;
  tr.setAttribute('role', 'row');
  if (index === virtualState.activeIndex) tr.classList.add('virtual-row-active');

  // Date
  const dateTd = document.createElement('td');
  dateTd.dataset.label = 'Date';
  dateTd.textContent = formatDate(p.paid_at);
  tr.appendChild(dateTd);

  // Order ID — untrusted, rendered via textContent only
  const orderTd = document.createElement('td');
  orderTd.dataset.label = 'Order ID';
  const orderCode = document.createElement('code');
  orderCode.textContent = p.order_id ?? '';
  orderTd.appendChild(orderCode);
  appendCopyButton(orderTd, p.order_id, 'Copy order ID');
  tr.appendChild(orderTd);

  // Merchant — untrusted, rendered via textContent only
  const merchantTd = document.createElement('td');
  merchantTd.dataset.label = 'Merchant';
  const merchantCode = document.createElement('code');
  const merchantAddress = p.merchant_address ?? '';
  merchantCode.title = merchantAddress;
  merchantCode.textContent = `${merchantAddress.slice(0, 8)}\u2026`;
  merchantTd.appendChild(merchantCode);
  appendCopyButton(merchantTd, merchantAddress, 'Copy address');
  if (p.merchant_verified) {
    merchantTd.appendChild(createVerifiedBadge());
  }
  tr.appendChild(merchantTd);

  // Amount
  const amountTd = document.createElement('td');
  amountTd.dataset.label = 'Amount';
  amountTd.className = 'amount-cell';
  amountTd.textContent = amountDisplay;
  tr.appendChild(amountTd);

  // Status — untrusted, rendered via textContent only
  const statusTd = document.createElement('td');
  statusTd.dataset.label = 'Status';
  statusTd.appendChild(createStatusBadge(p.status));
  tr.appendChild(statusTd);

  return tr;
}

function renderVirtualWindow() {
  const { payments, scrollEl, spacer, rowsEl } = virtualState;
  if (!scrollEl || !spacer || !rowsEl) return;

  const total = payments.length;
  const viewportHeight = scrollEl.clientHeight || VIRTUAL_ROW_HEIGHT * 10;
  const scrollTop = scrollEl.scrollTop;

  const firstVisible = Math.floor(scrollTop / VIRTUAL_ROW_HEIGHT);
  const visibleCount = Math.ceil(viewportHeight / VIRTUAL_ROW_HEIGHT);
  const start = Math.max(0, firstVisible - VIRTUAL_OVERSCAN);
  const end = Math.min(total, firstVisible + visibleCount + VIRTUAL_OVERSCAN);

  spacer.style.height = `${total * VIRTUAL_ROW_HEIGHT}px`;

  // Skip DOM work when the visible window has not changed.
  if (start === virtualState.start && end === virtualState.end && rowsEl.childElementCount === end - start) {
    return;
  }
  virtualState.start = start;
  virtualState.end = end;

  const fragment = document.createDocumentFragment();
  for (let i = start; i < end; i++) {
    fragment.appendChild(buildPaymentRow(payments[i], i));
  }
  rowsEl.innerHTML = '';
  rowsEl.appendChild(fragment);
  // Offset the window so it sits at the correct scroll position.
  rowsEl.style.transform = `translateY(${start * VIRTUAL_ROW_HEIGHT}px)`;
}

function scrollIndexIntoView(index) {
  const { scrollEl, payments } = virtualState;
  if (!scrollEl || index < 0 || index >= payments.length) return;
  const top = index * VIRTUAL_ROW_HEIGHT;
  const bottom = top + VIRTUAL_ROW_HEIGHT;
  const viewTop = scrollEl.scrollTop;
  const viewBottom = viewTop + scrollEl.clientHeight;
  if (top < viewTop) {
    scrollEl.scrollTop = top;
  } else if (bottom > viewBottom) {
    scrollEl.scrollTop = bottom - scrollEl.clientHeight;
  }
}

function handleVirtualKeydown(e) {
  const { payments, scrollEl } = virtualState;
  if (!scrollEl || !payments.length) return;
  if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') return;
  e.preventDefault();

  let next = virtualState.activeIndex;
  if (e.key === 'ArrowDown') next = Math.min(payments.length - 1, next + 1);
  else if (e.key === 'ArrowUp') next = Math.max(0, next - 1);
  else if (e.key === 'Home') next = 0;
  else if (e.key === 'End') next = payments.length - 1;

  virtualState.activeIndex = next;
  scrollIndexIntoView(next);
  renderVirtualWindow();

  // Preserve focus on the active row so keyboard users keep their place.
  const activeRow = virtualState.rowsEl
    ? virtualState.rowsEl.querySelector(`tr[data-index="${next}"]`)
    : null;
  if (activeRow) {
    activeRow.classList.add('virtual-row-active');
    activeRow.setAttribute('tabindex', '-1');
    activeRow.focus({ preventScroll: true });
  }
}

// ── Render rows ─────────────────────────────────────────────────────────────
function renderRows(payments) {
  const body  = document.getElementById('history-body');
  const empty = document.getElementById('empty-state');
  const list = Array.isArray(payments) ? payments : [];

  if (!list.length) {
    teardownVirtualScaffold();
    body.innerHTML = '';
    body.className = ''; // clear skeleton-body class
    empty.style.display = 'block';
    return;
  }
  empty.style.display = 'none';

  virtualState.payments = list;
  virtualState.currencyMode = getCurrencyMode();
  virtualState.activeIndex = -1;

  const scrollEl = ensureVirtualScaffold();
  if (!scrollEl) return;
  scrollEl.scrollTop = 0;
  virtualState.start = 0;
  virtualState.end = 0;
  renderVirtualWindow();
}

// ── Safe DOM builders for untrusted values ──────────────────────────────────
function createStatusBadge(status) {
  const entry = STATUS_MAP[status] || { label: status || 'Unknown', cls: 'status-unknown' };
  const span = document.createElement('span');
  span.className = `status-badge ${entry.cls}`;
  span.textContent = entry.label;
  return span;
}

function createVerifiedBadge() {
  const span = document.createElement('span');
  span.className = 'verified-badge';
  span.setAttribute('role', 'img');
  span.setAttribute('aria-label', 'Verified merchant — this merchant has been verified by LumenFlow');
  span.tabIndex = 0;
  span.textContent = '✔';
  const tooltip = document.createElement('span');
  tooltip.className = 'verified-tooltip';
  tooltip.textContent = 'This merchant has been verified by LumenFlow, confirming their identity and business legitimacy.';
  span.appendChild(tooltip);
  return span;
}

// copyButtonHtml returns static markup with the value only in a data attribute;
// parse it in an inert document and move the resulting node into the cell.
function appendCopyButton(cell, value, label) {
  const template = document.createElement('template');
  template.innerHTML = copyButtonHtml(value, label);
  const node = template.content.firstElementChild;
  if (node) cell.appendChild(node);
}

// ── Main update ─────────────────────────────────────────────────────────────
async function updateResults() {
  if (DEMO_MODE) {
    showTable();
    renderRows(MOCK_DATA);
    return;
  }

  const merchant = filters.merchant_address.trim();
  if (!merchant) {
    showTable();
    renderRows([]);
    document.getElementById('empty-state').style.display = 'block';
    document.getElementById('empty-state').textContent   = 'Enter a merchant address to load payment history.';
    return;
  }

  // Guards against invalid addresses arriving via URL params as well.
  if (validateAddress(merchant, { label: 'Merchant address' })) {
    showTable();
    renderRows([]);
    document.getElementById('empty-state').style.display = 'block';
    document.getElementById('empty-state').textContent   = 'Enter a valid merchant address (starts with G, 56 characters) to load payment history.';
    return;
  }

  showLoading();
  try {
    const payments = await fetchFromContract(merchant);
    showTable();
    renderRows(payments);
  } catch (e) {
    showError(e.message || 'Failed to fetch payment history from contract.');
  }
}

function retryFetch() { updateResults(); }

// ── Event Listeners ─────────────────────────────────────────────────────────
const inputBindings = [
  { id: 'merchant-address', key: 'merchant_address' },
  { id: 'date-start',       key: 'date_start'       },
  { id: 'date-end',         key: 'date_end'         },
  { id: 'amount-min',       key: 'amount_min'       },
  { id: 'amount-max',       key: 'amount_max'       },
  { id: 'token-selector',   key: 'token'            },
  { id: 'status-selector',  key: 'status'           },
];
// Validators for free-text filter inputs; other filters need no validation.
const filterValidators = {
  'merchant-address': v => validateAddress(v, { label: 'Merchant address', required: false }),
  'amount-min':       v => validateAmount(v, { label: 'Min amount', allowZero: true, required: false }),
  'amount-max':       v => validateAmount(v, { label: 'Max amount', allowZero: true, required: false }),
};

function showFilterError(id, message) {
  const errEl = document.getElementById(`${id}-err`);
  errEl.textContent = message;
  errEl.style.display = message ? 'block' : 'none';
  document.getElementById(id).classList.toggle('input-error', !!message);
}

// Applies a single filter value, validating it first. Returns true when the
// value was accepted so keyboard handlers can decide whether to close menus.
function applyFilter(id, key, value) {
  const validator = filterValidators[id];
  if (validator) {
    const message = validator(value);
    showFilterError(id, message);
    if (message) return false; // invalid values are never applied or sent to the contract
  }
  filters[key] = value;
  updateUrl();
  renderActiveFilters();
  updateResults();
  return true;
}

// Applies every filter from the current DOM state (used by Enter/Space on
// filter controls and by the "Apply filters" button).
function applyAllFilters() {
  inputBindings.forEach(({ id, key }) => {
    const el = document.getElementById(id);
    if (el) applyFilter(id, key, el.value);
  });
}

inputBindings.forEach(({ id, key }) => {
  const el = document.getElementById(id);
  el.addEventListener('change', e => {
    applyFilter(id, key, e.target.value);
  });
  // Enter/Space applies the selected filter immediately; Escape reverts the
  // control to the last applied value and closes any open dropdown.
  el.addEventListener('keydown', e => {
    if (e.key === 'Enter' || e.key === ' ' || e.key === 'Spacebar') {
      e.preventDefault();
      applyFilter(id, key, el.value);
      if (el.tagName === 'SELECT') el.blur();
    } else if (e.key === 'Escape' || e.key === 'Esc') {
      e.preventDefault();
      el.value = filters[key] || (key === 'status' ? 'Any' : '');
      showFilterError(id, '');
      if (el.tagName === 'SELECT') el.blur();
    }
  });
});

window.removeFilter = removeFilter;
window.retryFetch   = retryFetch;
// Exposed for the security regression test (issue #1531).
window.__historyRenderRows = renderRows;
window.addEventListener('popstate', initFromUrl);
renderModeBanner();
initCopyButtons(document.body);

// ── Currency display toggle ─────────────────────────────────────────────────
const currencyToggleEl = document.getElementById('currency-display-toggle');
if (currencyToggleEl) {
  currencyToggleEl.addEventListener('change', () => {
    // Re-render the visible window in place so scroll position is preserved.
    if (virtualState.payments.length && virtualState.scrollEl) {
      virtualState.currencyMode = getCurrencyMode();
      virtualState.start = 0;
      virtualState.end = 0;
      renderVirtualWindow();
    } else {
      updateResults();
    }
  });
}

initFromUrl();
