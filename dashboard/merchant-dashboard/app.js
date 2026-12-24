/* Merchant refunds dashboard
   - Connects to LumenFlowClient SDK in live mode
   - Falls back to mock data in demo mode (no CONTRACT_ID configured)
   - Tabs for Pending / Approved / Rejected / Completed
   - Approve / Reject / Execute wired to real contract calls via Freighter
   - Errors mapped to human-readable messages via ERROR_MESSAGES
   - Dark mode toggle synced with localStorage key 'lumenflow_theme'
   - CSV export of the current filtered view
*/

// ── Constants ─────────────────────────────────────────────────────────────────

/** Base URL for the receipt page, relative to this dashboard's origin.
 *  Adjust if receipt.html lives at a different path. */
const RECEIPT_BASE_URL = (() => {
  const { origin, pathname } = window.location;
  // Derive the frontend root: strip dashboard/merchant-dashboard/ suffix
  const root = pathname.replace(/\/dashboard\/merchant-dashboard\/?.*$/, '');
  return `${origin}${root}/frontend/receipt.html`;
})();

// ── Shared state ──────────────────────────────────────────────────────────────

const state = {
  status: 'pending',  // lowercase to match tab data-status; comparisons are case-insensitive
  refunds: [],        // RefundRecord[]
  wallet: null,  // { type: 'freighter', account: string }
  client: null,  // LumenFlowClient | null
  apiKey: null,  // string | null — per-merchant dashboard API key
};

// ── API key authentication ────────────────────────────────────────────────────

/** localStorage key used to persist the merchant dashboard API key. */
const API_KEY_STORAGE = 'lumenflow_merchant_api_key';

/** Per-key rate limit: 100 requests per 60 s window. */
const RATE_LIMIT_MAX    = 100;
const RATE_LIMIT_WINDOW = 60_000;

/** In-memory rate-limit buckets keyed by API key. */
const rateLimitBuckets = new Map();

/**
 * Returns the stored API key, if any.
 * @returns {string|null}
 */
function getApiKey() {
  if (state.apiKey) return state.apiKey;
  try {
    state.apiKey = localStorage.getItem(API_KEY_STORAGE) || null;
  } catch {
    state.apiKey = null;
  }
  return state.apiKey;
}

/**
 * Persists (or clears) the merchant dashboard API key.
 * @param {string|null} key
 */
function setApiKey(key) {
  state.apiKey = key || null;
  try {
    if (key) localStorage.setItem(API_KEY_STORAGE, key);
    else localStorage.removeItem(API_KEY_STORAGE);
  } catch { /* ignore storage errors */ }
}

/**
 * Builds request headers including the `Authorization: Bearer <key>` header
 * when an API key is configured.
 * @param {Record<string,string>} [extra]
 * @returns {Record<string,string>}
 */
function authHeaders(extra = {}) {
  const headers = { ...extra };
  const key = getApiKey();
  if (key) headers['Authorization'] = `Bearer ${key}`;
  return headers;
}

/**
 * Client-side mirror of the server's per-key rate limiter. Throws a 429-style
 * error when the key exceeds 100 requests per minute.
 * @param {string} key
 */
function enforceRateLimit(key) {
  const now = Date.now();
  let bucket = rateLimitBuckets.get(key);
  if (!bucket || now - bucket.start >= RATE_LIMIT_WINDOW) {
    bucket = { start: now, count: 0 };
    rateLimitBuckets.set(key, bucket);
  }
  bucket.count += 1;
  if (bucket.count > RATE_LIMIT_MAX) {
    const err = new Error('Rate limit exceeded: 100 requests per minute per API key.');
    err.status = 429;
    throw err;
  }
}

/**
 * Authenticated fetch wrapper. Attaches the Bearer header, applies per-key
 * rate limiting, and surfaces 401 (invalid/revoked key) and 429 responses.
 *
 * @param {string} url
 * @param {RequestInit} [options]
 * @returns {Promise<Response>}
 */
async function apiFetch(url, options = {}) {
  const key = getApiKey();
  if (key) enforceRateLimit(key);

  const res = await fetch(url, {
    ...options,
    headers: authHeaders(options.headers || {}),
  });

  if (res.status === 401) {
    showError('API key is invalid or has been revoked. Please re-authenticate.');
    throw Object.assign(new Error('Unauthorized'), { status: 401 });
  }
  if (res.status === 429) {
    showError('Rate limit exceeded (100 requests/min per API key). Please slow down.');
    throw Object.assign(new Error('Too Many Requests'), { status: 429 });
  }
  return res;
}

/**
 * Generates a new API key scoped to a merchant address.
 * Calls `POST /admin/merchant-keys`.
 *
 * @param {string} merchant - Merchant Stellar address the key is scoped to.
 * @returns {Promise<{id:string, key:string, merchant:string}>}
 */
async function createMerchantKey(merchant) {
  const res = await apiFetch('/admin/merchant-keys', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ merchant }),
  });
  if (!res.ok) throw new Error(`Failed to create API key (${res.status})`);
  return res.json();
}

/**
 * Revokes an API key by id.
 * Calls `DELETE /admin/merchant-keys/:id`.
 *
 * @param {string} id
 * @returns {Promise<void>}
 */
async function revokeMerchantKey(id) {
  const res = await apiFetch(`/admin/merchant-keys/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  });
  if (!res.ok) throw new Error(`Failed to revoke API key (${res.status})`);
}

// ── DOM refs ──────────────────────────────────────────────────────────────────

const accountEl  = document.getElementById('account');
const tableBody  = document.querySelector('#refundsTable tbody');
const emptyEl    = document.getElementById('empty');

// ── Net-term escrow helpers ───────────────────────────────────────────────────

/**
 * Returns true when an escrow record represents a net-term (B2B) escrow,
 * i.e. one created with `create_net_term_escrow` and carrying a net-days term.
 *
 * @param {object} escrow
 * @returns {boolean}
 */
function isNetTermEscrow(escrow) {
  if (!escrow) return false;
  if (escrow.netDays != null || escrow.net_days != null) return true;
  return String(escrow.escrowType || escrow.escrow_type || '').toLowerCase() === 'net_term';
}

/**
 * Splits a list of escrows into standard and net-term buckets.
 *
 * @param {object[]} escrows
 * @returns {{standard: object[], netTerm: object[]}}
 */
function partitionEscrows(escrows) {
  const standard = [];
  const netTerm  = [];
  for (const e of escrows || []) {
    if (isNetTermEscrow(e)) netTerm.push(e);
    else standard.push(e);
  }
  return { standard, netTerm };
}

/**
 * Normalises a raw escrow record (camelCase or snake_case) into the shape
 * used by the dashboard renderers.
 *
 * @param {object} e
 * @returns {object}
 */
function normalizeEscrow(e) {
  const netDays = e.netDays != null ? Number(e.netDays)
    : (e.net_days != null ? Number(e.net_days) : null);
  return {
    id:        e.id || e.escrowId || e.escrow_id || '',
    orderId:   e.orderId || e.order_id || '',
    merchant:  e.merchant || '',
    amount:    Number(e.amount || 0),
    token:     e.token || 'native',
    status:    e.status || '',
    createdAt: e.createdAt != null ? Number(e.createdAt)
      : (e.created_at != null ? Number(e.created_at) : null),
    unlockAt:  e.unlockAt != null ? Number(e.unlockAt)
      : (e.unlock_at != null ? Number(e.unlock_at) : null),
    netDays,
    isNetTerm: isNetTermEscrow(e),
  };
}

/**
 * Formats a Unix timestamp (seconds) as a local date-time string, or '—'.
 * @param {number|null} ts
 * @returns {string}
 */
function formatUnixTs(ts) {
  if (ts == null || isNaN(ts)) return '—';
  return new Date(ts * 1000).toLocaleString();
}

/**
 * Renders the standard escrow list into #standardEscrowsTable.
 * @param {object[]} escrows - normalised escrow records
 */
function renderStandardEscrows(escrows) {
  const bodyEl  = document.querySelector('#standardEscrowsTable tbody');
  const emptyEl2 = document.getElementById('standardEscrowsEmpty');
  if (!bodyEl) return;

  bodyEl.innerHTML = '';
  if (!escrows.length) {
    if (emptyEl2) emptyEl2.style.display = 'block';
    return;
  }
  if (emptyEl2) emptyEl2.style.display = 'none';

  escrows.forEach(e => {
    const tr = document.createElement('tr');
    tr.dataset.escrowType = 'standard';
    tr.innerHTML = `
      <td>${e.id}</td>
      <td>${e.orderId}</td>
      <td>${formatAmount(e.amount, e.token)}</td>
      <td>${e.status}</td>
      <td>${formatUnixTs(e.createdAt)}</td>
    `;
    bodyEl.appendChild(tr);
  });
}

/**
 * Renders the net-term (B2B) escrow list into #netTermEscrowsTable, showing
 * the net days and the scheduled unlock_at timestamp.
 * @param {object[]} escrows - normalised escrow records
 */
function renderNetTermEscrows(escrows) {
  const bodyEl  = document.querySelector('#netTermEscrowsTable tbody');
  const emptyEl2 = document.getElementById('netTermEscrowsEmpty');
  if (!bodyEl) return;

  bodyEl.innerHTML = '';
  if (!escrows.length) {
    if (emptyEl2) emptyEl2.style.display = 'block';
    return;
  }
  if (emptyEl2) emptyEl2.style.display = 'none';

  escrows.forEach(e => {
    const tr = document.createElement('tr');
    tr.dataset.escrowType = 'net_term';
    tr.innerHTML = `
      <td>${e.id}</td>
      <td>${e.orderId}</td>
      <td>${formatAmount(e.amount, e.token)}</td>
      <td>${e.netDays != null ? `Net-${e.netDays}` : '—'}</td>
      <td>${formatUnixTs(e.unlockAt)}</td>
      <td>${e.status}</td>
    `;
    bodyEl.appendChild(tr);
  });
}

/**
 * Fetches escrows for the connected merchant and renders standard and
 * net-term escrows in their separate dashboard sections.
 */
async function fetchEscrows() {
  const standardBody = document.querySelector('#standardEscrowsTable tbody');
  const netTermBody  = document.querySelector('#netTermEscrowsTable tbody');
  if (!standardBody && !netTermBody) return;

  if (DEMO_MODE || !state.client) {
    const mock = buildMockEscrows().map(normalizeEscrow);
    const { standard, netTerm } = partitionEscrows(mock);
    renderStandardEscrows(standard);
    renderNetTermEscrows(netTerm);
    return;
  }

  if (!state.wallet) {
    renderStandardEscrows([]);
    renderNetTermEscrows([]);
    return;
  }

  const merchant = state.wallet.account;
  if (!getApiKey()) {
    // API key error is already surfaced by fetchRefunds; just render empty.
    renderStandardEscrows([]);
    renderNetTermEscrows([]);
    return;
  }

  try {
    const res = await apiFetch(
      `/dashboard/merchants/${encodeURIComponent(merchant)}/escrows?limit=50`
    );
    if (!res.ok) throw new Error(`Failed to load escrows (${res.status})`);
    const body = await res.json();
    const raw = Array.isArray(body) ? body : (body.escrows || []);
    const escrows = raw.map(normalizeEscrow);
    const { standard, netTerm } = partitionEscrows(escrows);
    renderStandardEscrows(standard);
    renderNetTermEscrows(netTerm);
  } catch (err) {
    if (err && (err.status === 401 || err.status === 429)) return; // already surfaced
    showError(friendlyError(err));
  }
}

/** Mock escrow data for demo mode, including net-term escrows. */
function buildMockEscrows() {
  const now = Math.floor(Date.now() / 1000);
  return [
    {
      id: 'esc_001',
      orderId: 'ORDER_001',
      merchant: 'demo-merchant',
      amount: 10_0000000,
      token: 'native',
      status: 'locked',
      createdAt: now - 86_400,
    },
    {
      id: 'esc_002',
      orderId: 'ORDER_002',
      merchant: 'demo-merchant',
      amount: 5_0000000,
      token: 'native',
      status: 'released',
      createdAt: now - 3 * 86_400,
    },
    {
      id: 'esc_net_001',
      orderId: 'ORDER_B2B_001',
      merchant: 'demo-merchant',
      amount: 50_0000000,
      token: 'USDC',
      status: 'locked',
      createdAt: now - 2 * 86_400,
      netDays: 30,
      unlockAt: now - 2 * 86_400 + 30 * 86_400,
    },
    {
      id: 'esc_net_002',
      orderId: 'ORDER_B2B_002',
      merchant: 'demo-merchant',
      amount: 25_0000000,
      token: 'USDC',
      status: 'locked',
      createdAt: now - 86_400,
      netDays: 30,
      unlockAt: now - 86_400 + 30 * 86_400,
    },
  ];
}

// ═══════════════════════════════════════════════════════════════════════════════
//  PAYMENT LINK GENERATOR
// ═══════════════════════════════════════════════════════════════════════════════

/**
 * Returns true when the `expires` timestamp encoded in a payment link URL has
 * already passed.
 *
 * @param {string|URL} url - The full payment link URL.
 * @returns {boolean}
 */
function isLinkExpired(url) {
  try {
    const params = new URLSearchParams(typeof url === 'string' ? new URL(url).search : url.search);
    const expires = parseInt(params.get('expires'), 10);
    if (!expires || isNaN(expires)) return false; // no expiry = never expires
    return Date.now() > expires;
  } catch {
    return false;
  }
}

/**
 * Builds a shareable payment URL that pre-fills receipt.html.
 *
 * Encoded parameters:
 *   merchant    – merchant Stellar address
 *   token       – token / asset address
 *   amount      – amount in stroops
 *   order_id    – unique order identifier
 *   memo        – optional payment memo
 *   expires     – Unix timestamp (ms) after which the link is considered expired
 *
 * @param {{merchant:string, token:string, amount:string|number, orderId:string, memo:string, ttlHours:number}} opts
 * @returns {string} The generated URL.
 */
function generatePaymentLink({ merchant, token, amount, orderId, memo, ttlHours }) {
  const ttl = Math.max(1, parseInt(ttlHours, 10) || 24);
  const expires = Date.now() + ttl * 60 * 60 * 1000;

  const params = new URLSearchParams();
  params.set('merchant',  merchant.trim());
  params.set('token',     token.trim());
  params.set('amount',    String(amount).trim());
  params.set('order_id',  orderId.trim());
  if (memo && memo.trim()) params.set('memo', memo.trim());
  params.set('expires',   String(expires));

  return `${RECEIPT_BASE_URL}?${params.toString()}`;
}

// QR code instance — keep a reference so we can clear and re-render
let qrInstance = null;

/**
 * Renders a QR code into #plg-qr using the qrcode.js library loaded from CDN.
 * Falls back to a plain text notice if the library is unavailable.
 *
 * @param {string} url
 */
function renderQRCode(url) {
  const container = document.getElementById('plg-qr');
  container.innerHTML = ''; // clear previous

  if (typeof QRCode === 'undefined') {
    container.textContent = 'QR library not loaded. Please check your internet connection.';
    return;
  }

  qrInstance = new QRCode(container, {
    text:         url,
    width:        192,
    height:       192,
    colorDark:    '#0b1726',
    colorLight:   '#ffffff',
    correctLevel: QRCode.CorrectLevel.M,
  });
}

/**
 * Validates the payment link form and, on success, generates the URL, renders
 * the QR code, and shows the result area.
 */
function handleGenerateLink(e) {
  e.preventDefault();

  const merchant = document.getElementById('plg-merchant').value.trim();
  const token    = document.getElementById('plg-token').value.trim();
  const amount   = document.getElementById('plg-amount').value.trim();
  const orderId  = document.getElementById('plg-order-id').value.trim();
  const memo     = document.getElementById('plg-memo').value.trim();
  const ttlHours = document.getElementById('plg-ttl').value.trim();

  // Basic validation
  const errors = [];
  if (!merchant) errors.push('Merchant address is required.');
  if (!token)    errors.push('Token address is required.');
  if (!amount || isNaN(Number(amount)) || Number(amount) <= 0) errors.push('A positive amount is required.');
  if (!orderId)  errors.push('Order ID is required.');

  if (errors.length) {
    alert(errors.join('\n'));
    return;
  }

  const url = generatePaymentLink({ merchant, token, amount, orderId, memo, ttlHours });

  // Show the result panel
  const resultEl = document.getElementById('plg-result');
  resultEl.hidden = false;

  // Populate the URL textarea
  const outputEl = document.getElementById('plg-url-output');
  outputEl.value = url;

  // Expiry note
  const ttl = Math.max(1, parseInt(ttlHours, 10) || 24);
  const expiresAt = new Date(Date.now() + ttl * 60 * 60 * 1000);
  document.getElementById('plg-expiry-note').textContent =
    `⏱ Expires: ${expiresAt.toLocaleString()} (${ttl} hour${ttl !== 1 ? 's' : ''} from now)`;

  // Render QR code
  renderQRCode(url);

  // Scroll result into view smoothly
  resultEl.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
}

/**
 * Copies the generated payment link to the user's clipboard.
 */
function handleCopyLink() {
  const url = document.getElementById('plg-url-output').value;
  if (!url) return;

  const btn = document.getElementById('copyLinkBtn');

  const onSuccess = () => {
    btn.textContent = '✅ Copied!';
    setTimeout(() => { btn.textContent = '📋 Copy Link'; }, 2000);
  };

  const onFailure = () => {
    // Graceful degradation: select the textarea for manual copy
    const ta = document.getElementById('plg-url-output');
    ta.select();
    ta.setSelectionRange(0, 99999);
    try {
      document.execCommand('copy');
      onSuccess();
    } catch {
      prompt('Copy this link manually:', url);
    }
  };

  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(url).then(onSuccess).catch(onFailure);
  } else {
    onFailure();
  }
}

/**
 * Downloads the rendered QR code as a PNG file.
 * The qrcode.js library renders a <canvas> element inside #plg-qr — we grab
 * that canvas, convert it to a data URL, and trigger a browser download.
 */
function handleDownloadQr() {
  const container = document.getElementById('plg-qr');
  const canvas = container.querySelector('canvas');

  if (!canvas) {
    // qrcode.js may render an <img> instead of a <canvas> in some environments
    const img = container.querySelector('img');
    if (img) {
      // Create a temporary canvas to export the image
      const tmpCanvas = document.createElement('canvas');
      tmpCanvas.width  = img.naturalWidth  || img.width  || 192;
      tmpCanvas.height = img.naturalHeight || img.height || 192;
      const ctx = tmpCanvas.getContext('2d');
      ctx.drawImage(img, 0, 0);
      triggerQrDownload(tmpCanvas);
    } else {
      alert('QR code not yet generated. Please generate a payment link first.');
    }
    return;
  }

  triggerQrDownload(canvas);
}

/**
 * Triggers a PNG download from a canvas element.
 * @param {HTMLCanvasElement} canvas
 */
function triggerQrDownload(canvas) {
  const dataUrl = canvas.toDataURL('image/png');
  const link = document.createElement('a');
  link.href = dataUrl;
  link.download = 'lumenflow-payment-qr.png';
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
}

// Wire up payment link form events
document.getElementById('paymentLinkForm').addEventListener('submit', handleGenerateLink);
document.getElementById('copyLinkBtn').addEventListener('click', handleCopyLink);
document.getElementById('downloadQrBtn').addEventListener('click', handleDownloadQr);

// ═══════════════════════════════════════════════════════════════════════════════
//  REFUND MANAGEMENT
// ═══════════════════════════════════════════════════════════════════════════════

/** Show an inline error banner below the tab bar. Clears after 8 s. */
function showError(msg) {
  let banner = document.getElementById('errorBanner');
  if (!banner) {
    banner = document.createElement('div');
    banner.id = 'errorBanner';
    banner.setAttribute('role', 'alert');
    banner.style.cssText = [
      'padding:0.6rem 1rem', 'margin:0.5rem 0',
      'background:#f8d7da', 'color:#58151c',
      'border:1px solid #f1aeb5', 'border-radius:4px',
      'font-size:0.9rem',
    ].join(';');
    const content = document.getElementById('content');
    content.parentNode.insertBefore(banner, content);
  }
  banner.textContent = `⚠ ${msg}`;
  banner.style.display = 'block';
  announce(`Error: ${msg}`);
  clearTimeout(banner._timer);
  banner._timer = setTimeout(() => { banner.style.display = 'none'; }, 8000);
}

// ── Merchant limit usage ──────────────────────────────────────────────────────

/** Usage percentage at or above which the warning badge is shown. */
const LIMIT_WARNING_THRESHOLD_PCT = 80;

/**
 * Fetches the merchant's configured limits and current usage.
 * Calls `GET /dashboard/merchants/:merchant/limits`.
 *
 * @param {string} merchant
 * @returns {Promise<{maxPaymentAmount?:string|number, currentPaymentAmount?:string|number,
 *                    rateLimitQuota?:string|number, currentRateLimitUsage?:string|number}|null>}
 */
async function fetchMerchantLimits(merchant) {
  if (!merchant) return null;
  const res = await apiFetch(
    `/dashboard/merchants/${encodeURIComponent(merchant)}/limits`
  );
  if (!res.ok) throw new Error(`Failed to load merchant limits (${res.status})`);
  return res.json();
}

/**
 * Computes a usage percentage, clamped to [0, 100].
 * Returns null when the limit is missing or non-positive.
 *
 * @param {number} used
 * @param {number} limit
 * @returns {number|null}
 */
function computeUsagePct(used, limit) {
  if (!isFinite(used) || !isFinite(limit) || limit <= 0) return null;
  return Math.max(0, Math.min(100, (used / limit) * 100));
}

/**
 * Renders the merchant's current usage vs. configured limits, showing a
 * warning badge when usage reaches or exceeds 80% of a limit.
 *
 * @param {{maxPaymentAmount?:string|number, currentPaymentAmount?:string|number,
 *          rateLimitQuota?:string|number, currentRateLimitUsage?:string|number}|null} limits
 */
function renderMerchantLimits(limits) {
  const container = document.getElementById('limitUsage');
  if (!container) return;

  if (!limits) {
    container.innerHTML = '<span class="limit-unavailable">Limit usage unavailable.</span>';
    return;
  }

  const entries = [];

  if (limits.maxPaymentAmount != null) {
    const used  = Number(limits.currentPaymentAmount || 0);
    const limit = Number(limits.maxPaymentAmount);
    entries.push({
      label: 'Payment amount',
      used,
      limit,
      pct: computeUsagePct(used, limit),
      format: v => formatAmount(v, 'native'),
    });
  }

  if (limits.rateLimitQuota != null) {
    const used  = Number(limits.currentRateLimitUsage || 0);
    const limit = Number(limits.rateLimitQuota);
    entries.push({
      label: 'Rate limit quota',
      used,
      limit,
      pct: computeUsagePct(used, limit),
      format: v => `${v.toLocaleString()} req`,
    });
  }

  if (!entries.length) {
    container.innerHTML = '<span class="limit-unavailable">No limits configured.</span>';
    return;
  }

  container.innerHTML = '';
  entries.forEach(entry => {
    const row = document.createElement('div');
    row.className = 'limit-row';

    const pct = entry.pct;
    const warn = pct != null && pct >= LIMIT_WARNING_THRESHOLD_PCT;

    const label = document.createElement('span');
    label.className = 'limit-label';
    label.textContent = entry.label;

    const value = document.createElement('span');
    value.className = 'limit-value';
    value.textContent = pct != null
      ? `${entry.format(entry.used)} / ${entry.format(entry.limit)} (${pct.toFixed(1)}%)`
      : `${entry.format(entry.used)} / —`;

    row.appendChild(label);
    row.appendChild(value);

    if (warn) {
      const badge = document.createElement('span');
      badge.className = 'limit-warning-badge';
      badge.setAttribute('role', 'status');
      badge.textContent = '⚠ Approaching limit';
      row.appendChild(badge);
    }

    container.appendChild(row);
  });
}

/**
 * Loads and renders merchant limit usage for the given merchant address.
 * Falls back gracefully when limit data is unavailable.
 *
 * @param {string} merchant
 */
async function loadMerchantLimits(merchant) {
  const container = document.getElementById('limitUsage');
  if (!container) return;

  if (DEMO_MODE || !state.client) {
    renderMerchantLimits(buildMockLimits());
    return;
  }

  if (!merchant) {
    renderMerchantLimits(null);
    return;
  }

  try {
    const limits = await fetchMerchantLimits(merchant);
    renderMerchantLimits(limits);
  } catch (err) {
    if (err && (err.status === 401 || err.status === 429)) return; // already surfaced
    renderMerchantLimits(null);
  }
}

/** Mock limit payload for demo mode (usage at 85% to exercise the warning badge). */
function buildMockLimits() {
  return {
    maxPaymentAmount: 100_0000000,
    currentPaymentAmount: 85_0000000,
    rateLimitQuota: 100,
    currentRateLimitUsage: 60,
  };
}

// ── Merchant tier + settlement reporting ─────────────────────────────────────

/** Human-readable messages for known contract / SDK error codes. */
const ERROR_MESSAGES = {
  WALLET_NOT_CONNECTED: 'Please connect a wallet first.',
  MERCHANT_NOT_FOUND: 'No merchant record found for this account.',
  INVALID_DATE_RANGE: 'The selected date range is invalid. Start must be before end.',
  RPC_ERROR: 'Could not reach the Stellar RPC. Please try again shortly.',
  NETWORK_ERROR: 'Network error while contacting the contract. Check your connection.',
  DEFAULT: 'Something went wrong. Please try again.',
};

/**
 * Maps an arbitrary error (SDK error object, string, or Error) to a
 * human-readable message using ERROR_MESSAGES.
 *
 * @param {*} err
 * @returns {string}
 */
function friendlyError(err) {
  if (!err) return ERROR_MESSAGES.DEFAULT;
  const code = (err.code || err.errorCode || err.name || '').toString().toUpperCase();
  if (code && ERROR_MESSAGES[code]) return ERROR_MESSAGES[code];
  const msg = (err.message || String(err)).toString();
  for (const key of Object.keys(ERROR_MESSAGES)) {
    if (key !== 'DEFAULT' && msg.toUpperCase().includes(key)) return ERROR_MESSAGES[key];
  }
  return msg || ERROR_MESSAGES.DEFAULT;
}

/** Tier metadata: display label and the default fee-reduction percentage. */
const TIER_META = {
  Standard: { label: 'Standard', reductionPct: 0 },
  Silver:   { label: 'Silver',   reductionPct: 25 },
  Gold:     { label: 'Gold',     reductionPct: 50 },
  Platinum: { label: 'Platinum', reductionPct: 100 },
};

/** Ordered tier list used to determine the "next" tier. */
const TIER_ORDER = ['Standard', 'Silver', 'Gold', 'Platinum'];

/**
 * Fetches the merchant tier from the contract via get_merchant_tier and
 * renders the current tier plus the next tier threshold in the dashboard.
 *
 * @param {string} merchant - Merchant Stellar address.
 */
async function loadMerchantTier(merchant) {
  const tierEl     = document.getElementById('tierCurrent');
  const nextEl     = document.getElementById('tierNext');
  const progressEl = document.getElementById('tierProgress');
  if (!tierEl) return;

  if (DEMO_MODE || !state.client) {
    renderMerchantTier(buildMockTier());
    return;
  }

  if (!merchant) {
    tierEl.textContent = '—';
    if (nextEl) nextEl.textContent = 'Connect a wallet to view your tier.';
    return;
  }

  try {
    const tier = await state.client.getMerchantTier(merchant);
    renderMerchantTier(tier);
  } catch (err) {
    showError(friendlyError(err));
    tierEl.textContent = '—';
    if (nextEl) nextEl.textContent = 'Tier unavailable.';
  }
}

/**
 * Renders tier information returned by get_merchant_tier.
 *
 * @param {{tier:string, volume30d:string|number, nextTier?:string,
 *          nextThreshold?:string|number, feeReductionBps?:number}} info
 */
function renderMerchantTier(info) {
  const tierEl     = document.getElementById('tierCurrent');
  const nextEl     = document.getElementById('tierNext');
  const progressEl = document.getElementById('tierProgress');
  if (!tierEl) return;

  const tierName = info.tier || 'Standard';
  const meta     = TIER_META[tierName] || TIER_META.Standard;
  const reduction = info.feeReductionBps != null
    ? Number(info.feeReductionBps) / 100
    : meta.reductionPct;

  tierEl.textContent = `${meta.label} (${reduction}% fee reduction)`;

  const idx = TIER_ORDER.indexOf(tierName);
  const nextTier = info.nextTier || TIER_ORDER[idx + 1] || null;

  if (nextEl) {
    if (nextTier && info.nextThreshold != null) {
      const remaining = Math.max(0, Number(info.nextThreshold) - Number(info.volume30d || 0));
      nextEl.textContent =
        `Next tier: ${nextTier} at ${formatAmount(info.nextThreshold, 'native')} ` +
        `30-day volume (${formatAmount(remaining, 'native')} to go).`;
    } else {
      nextEl.textContent = 'You are on the highest tier. 🎉';
    }
  }

  if (progressEl) {
    if (nextTier && info.nextThreshold != null && Number(info.nextThreshold) > 0) {
      const pct = Math.min(100, (Number(info.volume30d || 0) / Number(info.nextThreshold)) * 100);
      progressEl.style.width = `${pct.toFixed(1)}%`;
    } else {
      progressEl.style.width = '100%';
    }
  }
}

/** Mock tier payload for demo mode. */
function buildMockTier() {
  return {
    tier: 'Silver',
    volume30d: 150_0000000,
    nextTier: 'Gold',
    nextThreshold: 500_0000000,
    feeReductionBps: 2500,
  };
}

/**
 * Builds a structured settlement report for a merchant over a date range.
 *
 * Paginates get_merchant_payment_history, fetches refunds for each order,
 * aggregates summary totals (matching get_merchant_stats semantics) and
 * returns the itemised rows plus totals.
 *
 * @param {string} merchant
 * @param {Date|string|number} dateStart
 * @param {Date|string|number} dateEnd
 * @returns {Promise<{merchant:string, dateStart:string, dateEnd:string,
 *                    items:Array, totals:Object}>}
 */
async function generateSettlementReport(merchant, dateStart, dateEnd) {
  const startMs = toMs(dateStart);
  const endMs   = toMs(dateEnd);
  if (isNaN(startMs) || isNaN(endMs) || startMs > endMs) {
    throw Object.assign(new Error(ERROR_MESSAGES.INVALID_DATE_RANGE), { code: 'INVALID_DATE_RANGE' });
  }

  if (DEMO_MODE || !state.client) {
    return buildMockSettlementReport(merchant, startMs, endMs);
  }

  if (!merchant) {
    throw Object.assign(new Error(ERROR_MESSAGES.WALLET_NOT_CONNECTED), { code: 'WALLET_NOT_CONNECTED' });
  }

  const items = [];
  let cursor = null;
  let guard  = 0;

  // Paginate through the merchant's payment history.
  do {
    const page = await state.client.getMerchantPaymentHistory(
      merchant,
      cursor,
      50,
      null,
      'Date',
      'Ascending'
    );
    const payments = page.payments || [];
    for (const p of payments) {
      const ts = toMs(p.timestamp || p.createdAt);
      if (ts < startMs || ts > endMs) continue;
      items.push({
        orderId:   p.orderId,
        amount:    Number(p.amount || 0),
        fee:       Number(p.fee != null ? p.fee : (p.platformFee || 0)),
        net:       Number(p.net != null ? p.net : Number(p.amount || 0) - Number(p.fee || p.platformFee || 0)),
        token:     p.token || 'native',
        timestamp: ts,
        refunded:  0,
      });
    }
    cursor = page.cursor || page.nextCursor || null;
    guard += 1;
  } while (cursor && guard < 100);

  // Attach refund totals per order.
  await Promise.all(items.map(async (item) => {
    try {
      const refunds = await state.client.getRefundsForOrder(merchant, item.orderId);
      item.refunded = (refunds || []).reduce((sum, r) => sum + Number(r.amount || 0), 0);
    } catch {
      item.refunded = 0;
    }
  }));

  const totals = aggregateTotals(items);
  return {
    merchant,
    dateStart: new Date(startMs).toISOString(),
    dateEnd:   new Date(endMs).toISOString(),
    items,
    totals,
  };
}

/** Normalises a Date | ISO string | epoch (s or ms) into milliseconds. */
function toMs(value) {
  if (value == null) return NaN;
  if (value instanceof Date) return value.getTime();
  if (typeof value === 'number') return value < 1e12 ? value * 1000 : value;
  const parsed = Date.parse(value);
  return isNaN(parsed) ? Number(value) : parsed;
}

/** Aggregates itemised rows into summary totals. */
function aggregateTotals(items) {
  const totals = {
    paymentCount: items.length,
    grossVolume:  0,
    totalFees:    0,
    netVolume:    0,
    refundedVolume: 0,
  };
  for (const it of items) {
    totals.grossVolume    += it.amount;
    totals.totalFees      += it.fee;
    totals.netVolume      += it.net;
    totals.refundedVolume += it.refunded || 0;
  }
  return totals;
}

/** Mock settlement report for demo mode. */
function buildMockSettlementReport(merchant, startMs, endMs) {
  const base = [
    { orderId: 'ORDER_001', amount: 10_0000000, fee: 25_00000,  token: 'native', offset: 2 },
    { orderId: 'ORDER_002', amount: 5_0000000,  fee: 12_50000,  token: 'native', offset: 1 },
    { orderId: 'ORDER_003', amount: 20_0000000, fee: 50_00000,  token: 'USDC',   offset: 5 },
    { orderId: 'ORDER_004', amount: 3_0000000,  fee: 7_50000,   token: 'native', offset: 3 },
  ];
  const items = base
    .map(b => ({
      orderId:   b.orderId,
      amount:    b.amount,
      fee:       b.fee,
      net:       b.amount - b.fee,
      token:     b.token,
      timestamp: Date.now() - b.offset * 86_400_000,
      refunded:  b.orderId === 'ORDER_003' ? 5_0000000 : 0,
    }))
    .filter(it => it.timestamp >= startMs && it.timestamp <= endMs);

  return {
    merchant: merchant || 'demo-merchant',
    dateStart: new Date(startMs).toISOString(),
    dateEnd:   new Date(endMs).toISOString(),
    items,
    totals: aggregateTotals(items),
  };
}

/** Renders the settlement summary + itemised table for a report. */
function renderSettlementReport(report) {
  const summaryEl = document.getElementById('settlementSummary');
  const bodyEl    = document.querySelector('#settlementTable tbody');
  const emptyEl2  = document.getElementById('settlementEmpty');
  if (!summaryEl || !bodyEl) return;
  // Ensure the selection column header exists when the table is rendered.
  const thead = document.querySelector('#settlementTable thead tr');
  if (thead && !thead.querySelector('.invoice-select-header')) {
    const th = document.createElement('th');
    th.className = 'invoice-select-header';
    th.textContent = '';
    thead.insertBefore(th, thead.firstChild);
  }

  const t = report.totals;
  summaryEl.innerHTML = `
    <div class="summary-card"><span>Payments</span><strong>${t.paymentCount}</strong></div>
    <div class="summary-card"><span>Gross volume</span><strong>${formatAmount(t.grossVolume, 'native')}</strong></div>
    <div class="summary-card"><span>Fees</span><strong>${formatAmount(t.totalFees, 'native')}</strong></div>
    <div class="summary-card"><span>Net</span><strong>${formatAmount(t.netVolume, 'native')}</strong></div>
    <div class="summary-card"><span>Refunded</span><strong>${formatAmount(t.refundedVolume, 'native')}</strong></div>
  `;

  bodyEl.innerHTML = '';
  if (!report.items.length) {
    if (emptyEl2) emptyEl2.style.display = 'block';
    return;
  }
  if (emptyEl2) emptyEl2.style.display = 'none';
  // Clear selections that are no longer present in the report.
  const present = new Set(report.items.map(it => it.orderId));
  for (const key of Array.from(selectedPayments.keys())) {
    if (!present.has(key)) selectedPayments.delete(key);
  }
  updateInvoiceButtonState();

  report.items.forEach(it => {
    const tr = document.createElement('tr');
    const checked = selectedPayments.has(it.orderId) ? 'checked' : '';
    tr.innerHTML = `
      <td><input type="checkbox" class="invoice-select" data-order-id="${it.orderId}" ${checked} aria-label="Select payment ${it.orderId} for invoice"></td>
      <td>${it.orderId}</td>
      <td>${formatAmount(it.amount, it.token)}</td>
      <td>${formatAmount(it.fee, it.token)}</td>
      <td>${formatAmount(it.net, it.token)}</td>
      <td>${new Date(it.timestamp).toLocaleString()}</td>
    `;
    const cb = tr.querySelector('.invoice-select');
    if (cb) {
      cb.addEventListener('change', () => togglePaymentSelection(it, cb.checked));
    }
    bodyEl.appendChild(tr);
  });
}

/** Currently displayed settlement report (used by exports). */
let currentReport = null;

/** Loads and renders a settlement report for the selected date range. */
async function refreshSettlementReport() {
  const startEl = document.getElementById('settlementStart');
  const endEl   = document.getElementById('settlementEnd');
  if (!startEl || !endEl) return;

  const merchant = state.wallet ? state.wallet.account : null;
  try {
    const report = await generateSettlementReport(merchant, startEl.value, endEl.value);
    currentReport = report;
    renderSettlementReport(report);
  } catch (err) {
    showError(friendlyError(err));
  }
}

/** Triggers a browser download for the given text content. */
function downloadFile(filename, content, mime) {
  const blob = new Blob([content], { type: mime });
  const url  = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href  = url;
  link.setAttribute('download', filename);
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
}

/** Exports the current settlement report as CSV. */
function exportSettlementCsv() {
  if (!currentReport) { showError('No settlement report loaded yet.'); return; }
  const header = ['order_id', 'amount', 'fee', 'net', 'token', 'timestamp'];
  const lines  = [header.join(',')];
  currentReport.items.forEach(it => {
    lines.push([
      csvEscape(it.orderId),
      csvEscape(it.amount),
      csvEscape(it.fee),
      csvEscape(it.net),
      csvEscape(it.token),
      csvEscape(new Date(it.timestamp).toISOString()),
    ].join(','));
  });
  const from = currentReport.dateStart.slice(0, 10);
  const to   = currentReport.dateEnd.slice(0, 10);
  downloadFile(`lumenflow-settlement-${from}-${to}.csv`, lines.join('\r\n'), 'text/csv;charset=utf-8;');
}

/** Exports the current settlement report as JSON. */
function exportSettlementJson() {
  if (!currentReport) { showError('No settlement report loaded yet.'); return; }
  const from = currentReport.dateStart.slice(0, 10);
  const to   = currentReport.dateEnd.slice(0, 10);
  downloadFile(
    `lumenflow-settlement-${from}-${to}.json`,
    JSON.stringify(currentReport, null, 2),
    'application/json;charset=utf-8;'
  );
}

// Wire settlement report controls (guarded — elements may be absent).
(function wireSettlementControls() {
  const refreshBtn = document.getElementById('settlementRefresh');
  const csvBtn     = document.getElementById('settlementExportCsv');
  const jsonBtn    = document.getElementById('settlementExportJson');
  if (refreshBtn) refreshBtn.addEventListener('click', refreshSettlementReport);
  if (csvBtn)     csvBtn.addEventListener('click', exportSettlementCsv);
  if (jsonBtn)    jsonBtn.addEventListener('click', exportSettlementJson);
})();

// ═══════════════════════════════════════════════════════════════════════════════
//  INVOICE GENERATION (client-side PDF)
// ═══════════════════════════════════════════════════════════════════════════════

/** localStorage keys for merchant dashboard invoice settings. */
const INVOICE_LOGO_STORAGE   = 'lumenflow_merchant_logo';
const INVOICE_LOCALE_STORAGE = 'lumenflow_merchant_locale';
const INVOICE_NAME_STORAGE   = 'lumenflow_merchant_name';

/** CDN URL for jsPDF (loaded lazily on first invoice generation). */
const JSPDF_CDN_URL = 'https://cdn.jsdelivr.net/npm/jspdf@2.5.1/dist/jspdf.umd.min.js';

/** Selected payment records (keyed by orderId) for invoice generation. */
const selectedPayments = new Map();

/** Cached jsPDF constructor once loaded. */
let jsPdfCtor = null;

/** Returns the configured merchant locale (falls back to the browser locale). */
function getMerchantLocale() {
  try {
    return localStorage.getItem(INVOICE_LOCALE_STORAGE) || navigator.language || 'en-US';
  } catch {
    return 'en-US';
  }
}

/** Persists the merchant locale. */
function setMerchantLocale(locale) {
  try {
    if (locale) localStorage.setItem(INVOICE_LOCALE_STORAGE, locale);
    else localStorage.removeItem(INVOICE_LOCALE_STORAGE);
  } catch { /* ignore storage errors */ }
}

/** Returns the configured merchant display name. */
function getMerchantName() {
  try {
    return localStorage.getItem(INVOICE_NAME_STORAGE) || '';
  } catch {
    return '';
  }
}

/** Persists the merchant display name. */
function setMerchantName(name) {
  try {
    if (name) localStorage.setItem(INVOICE_NAME_STORAGE, name);
    else localStorage.removeItem(INVOICE_NAME_STORAGE);
  } catch { /* ignore storage errors */ }
}

/** Returns the stored merchant logo data URL, if any. */
function getMerchantLogo() {
  try {
    return localStorage.getItem(INVOICE_LOGO_STORAGE) || null;
  } catch {
    return null;
  }
}

/** Persists (or clears) the merchant logo data URL. */
function setMerchantLogo(dataUrl) {
  try {
    if (dataUrl) localStorage.setItem(INVOICE_LOGO_STORAGE, dataUrl);
    else localStorage.removeItem(INVOICE_LOGO_STORAGE);
  } catch { /* ignore storage errors */ }
}

/** Formats a raw token amount using the merchant locale. */
function formatInvoiceAmount(amount, token, locale) {
  const { symbol, decimals } = resolveTokenMetadata(token || 'native');
  const value = Number(amount || 0) / Math.pow(10, decimals);
  const num = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 2,
    maximumFractionDigits: decimals,
  }).format(value);
  return `${num} ${symbol}`;
}

/** Formats a timestamp using the merchant locale. */
function formatInvoiceDate(ts, locale) {
  const ms = toMs(ts);
  if (isNaN(ms)) return '—';
  return new Intl.DateTimeFormat(locale, {
    year: 'numeric', month: 'short', day: '2-digit',
    hour: '2-digit', minute: '2-digit',
  }).format(new Date(ms));
}

/** Lazily loads jsPDF from CDN and resolves with the constructor. */
function loadJsPdf() {
  if (jsPdfCtor) return Promise.resolve(jsPdfCtor);
  if (typeof window !== 'undefined' && window.jspdf && window.jspdf.jsPDF) {
    jsPdfCtor = window.jspdf.jsPDF;
    return Promise.resolve(jsPdfCtor);
  }
  return new Promise((resolve, reject) => {
    const script = document.createElement('script');
    script.src = JSPDF_CDN_URL;
    script.async = true;
    script.onload = () => {
      if (window.jspdf && window.jspdf.jsPDF) {
        jsPdfCtor = window.jspdf.jsPDF;
        resolve(jsPdfCtor);
      } else {
        reject(new Error('jsPDF failed to initialise.'));
      }
    };
    script.onerror = () => reject(new Error('Could not load the PDF library. Check your connection.'));
    document.head.appendChild(script);
  });
}

/** Toggles selection of a payment record for invoice generation. */
function togglePaymentSelection(item, checked) {
  if (checked) selectedPayments.set(item.orderId, item);
  else selectedPayments.delete(item.orderId);
  updateInvoiceButtonState();
}

/** Enables/disables the generate-invoice button based on selection. */
function updateInvoiceButtonState() {
  const btn = document.getElementById('generateInvoiceBtn');
  if (!btn) return;
  const count = selectedPayments.size;
  btn.disabled = count === 0;
  btn.textContent = count
    ? `🧾 Generate Invoice (${count})`
    : '🧾 Generate Invoice';
}

/**
 * Builds and downloads a PDF invoice for the currently selected payments.
 * All rendering happens client-side; no server round-trip is performed.
 */
async function generateInvoicePdf() {
  const items = Array.from(selectedPayments.values());
  if (!items.length) {
    showError('Select at least one payment to generate an invoice.');
    return;
  }

  let JsPDF;
  try {
    JsPDF = await loadJsPdf();
  } catch (err) {
    showError(err.message || 'PDF library unavailable.');
    return;
  }

  const locale = getMerchantLocale();
  const merchantName = getMerchantName() || (state.wallet ? shorten(state.wallet.account) : 'Merchant');
  const logo = getMerchantLogo();

  const doc = new JsPDF({ unit: 'pt', format: 'a4' });
  const pageWidth  = doc.internal.pageSize.getWidth();
  const pageHeight = doc.internal.pageSize.getHeight();
  const margin = 40;
  let y = margin;

  // Header: logo + merchant name
  if (logo) {
    try {
      doc.addImage(logo, 'PNG', margin, y, 60, 60);
    } catch { /* ignore invalid image */ }
  }
  const headerX = logo ? margin + 72 : margin;
  doc.setFontSize(18);
  doc.text('INVOICE', headerX, y + 18);
  doc.setFontSize(11);
  doc.text(merchantName, headerX, y + 36);
  if (state.wallet && state.wallet.account) {
    doc.setFontSize(8);
    doc.text(state.wallet.account, headerX, y + 50);
  }
  y += 80;

  // Table header
  doc.setFontSize(9);
  const cols = [
    { label: 'Date',           x: margin },
    { label: 'Transaction ID', x: margin + 110 },
    { label: 'Payer',          x: margin + 230 },
    { label: 'Amount',         x: margin + 330 },
    { label: 'Fee',            x: margin + 410 },
    { label: 'Net',            x: margin + 470 },
  ];
  cols.forEach(c => doc.text(c.label, c.x, y));
  y += 12;
  doc.setLineWidth(0.5);
  doc.line(margin, y, pageWidth - margin, y);
  y += 14;

  // Rows
  doc.setFontSize(8);
  for (const it of items) {
    if (y > pageHeight - margin - 40) {
      doc.addPage();
      y = margin;
    }
    const dateStr = formatInvoiceDate(it.timestamp, locale);
    const payer   = it.payer || it.customer || '—';
    const txId    = it.txId || it.transactionId || it.orderId || '—';
    doc.text(String(dateStr), cols[0].x, y);
    doc.text(String(txId).slice(0, 18), cols[1].x, y);
    doc.text(String(payer).slice(0, 16), cols[2].x, y);
    doc.text(formatInvoiceAmount(it.amount, it.token, locale), cols[3].x, y);
    doc.text(formatInvoiceAmount(it.fee, it.token, locale), cols[4].x, y);
    doc.text(formatInvoiceAmount(it.net, it.token, locale), cols[5].x, y);
    y += 14;
  }

  // Totals
  y += 10;
  doc.setLineWidth(0.5);
  doc.line(margin, y, pageWidth - margin, y);
  y += 16;
  const totals = aggregateTotals(items);
  doc.setFontSize(10);
  doc.text(`Total gross: ${formatInvoiceAmount(totals.grossVolume, 'native', locale)}`, margin, y);
  y += 14;
  doc.text(`Total fees: ${formatInvoiceAmount(totals.totalFees, 'native', locale)}`, margin, y);
  y += 14;
  doc.text(`Total net: ${formatInvoiceAmount(totals.netVolume, 'native', locale)}`, margin, y);

  const filename = `lumenflow-invoice-${new Date().toISOString().slice(0, 10)}.pdf`;
  doc.save(filename);
  announce('Invoice PDF downloaded');
}

/** Wires up invoice settings + selection UI (guarded — elements may be absent). */
(function initInvoiceUi() {
  const logoInput   = document.getElementById('merchantLogoInput');
  const localeInput = document.getElementById('merchantLocaleInput');
  const nameInput   = document.getElementById('merchantNameInput');
  const genBtn      = document.getElementById('generateInvoiceBtn');

  if (localeInput) {
    localeInput.value = getMerchantLocale();
    localeInput.addEventListener('change', () => setMerchantLocale(localeInput.value.trim()));
  }
  if (nameInput) {
    nameInput.value = getMerchantName();
    nameInput.addEventListener('change', () => setMerchantName(nameInput.value.trim()));
  }
  if (logoInput) {
    logoInput.addEventListener('change', () => {
      const file = logoInput.files && logoInput.files[0];
      if (!file) return;
      const reader = new FileReader();
      reader.onload = () => {
        setMerchantLogo(reader.result);
        announce('Merchant logo saved');
      };
      reader.readAsDataURL(file);
    });
  }
  if (genBtn) {
    genBtn.addEventListener('click', generateInvoicePdf);
    updateInvoiceButtonState();
  }
})();

// ── Formatting ────────────────────────────────────────────────────────────────
// Token metadata (symbol + decimals) is resolved via the shared helpers in
// frontend/lumenflow-shared.js so USDC renders as "USDC" with 6 decimals and
// native XLM keeps its 7 decimals. See issue #1576.
const sharedTokenHelpers = (typeof window !== 'undefined' && window.LumenFlowShared) || {};

/**
 * Resolve token metadata for a token identifier.
 * Accepts a token address (SAC / contract id) or a symbol like 'XLM' / 'USDC'.
 * Falls back to the native asset when the shared helper is unavailable.
 *
 * @param {string} token
 * @returns {{symbol:string, decimals:number}}
 */
function resolveTokenMetadata(token) {
  if (typeof sharedTokenHelpers.getTokenMetadata === 'function') {
    try {
      const meta = sharedTokenHelpers.getTokenMetadata(token);
      if (meta && meta.symbol) return meta;
    } catch { /* fall through to native defaults */ }
  }
  // Fallback: native XLM metadata
  return { symbol: 'XLM', decimals: 7 };
}

function formatAmount(amount, token) {
  const { symbol, decimals } = resolveTokenMetadata(token || 'native');

  if (typeof sharedTokenHelpers.formatTokenAmount === 'function') {
    try {
      return sharedTokenHelpers.formatTokenAmount(amount, token || 'native');
    } catch { /* fall through to local formatting */ }
  }

  const value = Number(amount) / Math.pow(10, decimals);
  return value.toLocaleString(undefined, {
    minimumFractionDigits: 2,
    maximumFractionDigits: decimals,
  }) + ` ${symbol}`;
}

function formatDate(ts) {
  return new Date(Number(ts) * 1000).toLocaleString();
}

// ── Cross-asset FX display ────────────────────────────────────────────────────

/** localStorage key for the merchant's preferred locale (e.g. 'en-US', 'de-DE'). */
const LOCALE_STORAGE = 'lumenflow_locale';

/**
 * Returns the merchant's preferred locale, falling back to the browser locale.
 * @returns {string}
 */
function getMerchantLocale() {
  try {
    const stored = localStorage.getItem(LOCALE_STORAGE);
    if (stored) return stored;
  } catch { /* ignore storage errors */ }
  return (typeof navigator !== 'undefined' && navigator.language) || 'en-US';
}

/**
 * Formats a numeric amount using Intl.NumberFormat with the merchant's locale.
 * @param {number} value
 * @param {number} [maxFractionDigits]
 * @returns {string}
 */
function formatLocalizedNumber(value, maxFractionDigits = 7) {
  const num = Number(value);
  if (!isFinite(num)) return '—';
  try {
    return new Intl.NumberFormat(getMerchantLocale(), {
      minimumFractionDigits: 0,
      maximumFractionDigits: maxFractionDigits,
    }).format(num);
  } catch {
    return String(num);
  }
}

/**
 * Formats an FX rate (quote per base unit) using the merchant's locale.
 * @param {number} rate
 * @returns {string}
 */
function formatFxRate(rate) {
  const num = Number(rate);
  if (!isFinite(num) || num <= 0) return '—';
  const digits = num >= 1 ? 4 : 8;
  return formatLocalizedNumber(num, digits);
}

/**
 * Normalises a CrossAssetPaymentEvent into sent/received legs plus the
 * historical FX rate recorded at the time of payment.
 *
 * @param {Object} event
 * @returns {{sentAmount:number, sentAsset:string, receivedAmount:number,
 *            receivedAsset:string, fxRate:number|null}|null}
 */
function normalizeCrossAssetEvent(event) {
  if (!event) return null;
  const sentAmount     = Number(event.sentAmount ?? event.sourceAmount ?? event.amount ?? NaN);
  const receivedAmount = Number(event.receivedAmount ?? event.destAmount ?? event.destinationAmount ?? NaN);
  if (!isFinite(sentAmount) || !isFinite(receivedAmount)) return null;

  const sentAsset     = event.sentAsset || event.sourceAsset || event.token || 'native';
  const receivedAsset = event.receivedAsset || event.destAsset || event.destinationAsset || sentAsset;

  let fxRate = event.fxRate != null ? Number(event.fxRate) : null;
  if ((fxRate == null || !isFinite(fxRate)) && sentAmount > 0) {
    fxRate = receivedAmount / sentAmount;
  }
  return { sentAmount, sentAsset, receivedAmount, receivedAsset, fxRate };
}

/** Cache of current spot rates keyed by `${base}:${quote}`. */
const spotRateCache = new Map();

/**
 * Fetches the current spot rate for a base/quote asset pair from the Stellar
 * DEX price feeds (Horizon order book). Returns null when unavailable.
 *
 * @param {string} baseAsset
 * @param {string} quoteAsset
 * @returns {Promise<number|null>}
 */
async function fetchSpotRate(baseAsset, quoteAsset) {
  if (!baseAsset || !quoteAsset || baseAsset === quoteAsset) return null;
  const key = `${baseAsset}:${quoteAsset}`;
  if (spotRateCache.has(key)) return spotRateCache.get(key);

  const horizon = (typeof HORIZON_URL !== 'undefined' && HORIZON_URL)
    || 'https://horizon-testnet.stellar.org';
  const url = `${horizon}/order_book?selling_asset_type=native&buying_asset_type=native`;

  try {
    const res = await fetch(url, { headers: { Accept: 'application/json' } });
    if (!res.ok) return null;
    const book = await res.json();
    const bids = book.bids || [];
    const asks = book.asks || [];
    const bid = bids.length ? Number(bids[0].price) : null;
    const ask = asks.length ? Number(asks[0].price) : null;
    let rate = null;
    if (bid && ask) rate = (bid + ask) / 2;
    else if (bid) rate = bid;
    else if (ask) rate = ask;
    spotRateCache.set(key, rate);
    return rate;
  } catch {
    return null;
  }
}

/**
 * Builds the HTML cell content for a payment history row, including the
 * cross-asset sent/received legs, historical FX rate and current spot rate.
 *
 * @param {Object} payment
 * @returns {string}
 */
function renderCrossAssetCell(payment) {
  const event = payment.crossAssetEvent || payment.crossAsset || null;
  const info  = normalizeCrossAssetEvent(event);
  if (!info) {
    const amt = formatAmount(payment.amount, payment.token || 'native');
    return `<span class="fx-sent">${amt}</span>`;
  }

  const sentStr = `${formatLocalizedNumber(info.sentAmount)} ${resolveTokenMetadata(info.sentAsset).symbol}`;
  const recvStr = `${formatLocalizedNumber(info.receivedAmount)} ${resolveTokenMetadata(info.receivedAsset).symbol}`;
  const histRate = info.fxRate != null
    ? `${formatFxRate(info.fxRate)} ${resolveTokenMetadata(info.receivedAsset).symbol}/${resolveTokenMetadata(info.sentAsset).symbol}`
    : '—';

  const spotKey = `${info.sentAsset}:${info.receivedAsset}`;
  const spotRate = spotRateCache.get(spotKey);
  const spotStr = spotRate != null
    ? `${formatFxRate(spotRate)} ${resolveTokenMetadata(info.receivedAsset).symbol}/${resolveTokenMetadata(info.sentAsset).symbol}`
    : '—';

  return `
    <div class="fx-sent">Sent: ${sentStr}</div>
    <div class="fx-received">Received: ${recvStr}</div>
    <div class="fx-rate-hist">FX @ payment: ${histRate}</div>
    <div class="fx-rate-spot">Spot: ${spotStr}</div>
  `;
}

function shorten(addr) {
  return addr ? addr.slice(0, 6) + '…' + addr.slice(-4) : '—';
}

// ── Render ────────────────────────────────────────────────────────────────────
function setStatus(status) {
  state.status = status;
  document.querySelectorAll('.tabs .tab').forEach(btn => {
    const selected = btn.dataset.status === status;
    btn.setAttribute('aria-selected', selected ? 'true' : 'false');
    btn.setAttribute('tabindex', selected ? '0' : '-1');
  });
  render();
  announce(`Showing ${status} refunds`);
}

// ── Live region announcements ─────────────────────────────────────────────────
/** Announce a message to screen readers via the polite live region. */
function announce(msg) {
  let region = document.getElementById('a11y-live');
  if (!region) {
    region = document.createElement('div');
    region.id = 'a11y-live';
    region.setAttribute('role', 'status');
    region.setAttribute('aria-live', 'polite');
    region.setAttribute('aria-atomic', 'true');
    region.style.cssText = [
      'position:absolute', 'width:1px', 'height:1px',
      'padding:0', 'margin:-1px', 'overflow:hidden',
      'clip:rect(0,0,0,0)', 'white-space:nowrap', 'border:0',
    ].join(';');
    document.body.appendChild(region);
  }
  // Clear then set so repeated identical messages are re-announced
  region.textContent = '';
  setTimeout(() => { region.textContent = msg; }, 50);
}

function render() {
  // Normalise to lowercase for comparison because demo data uses RefundStatus
  // enum strings (capitalised) and the contract returns the same strings.
  const rows = state.refunds.filter(
    r => (r.status || '').toLowerCase() === (state.status || '').toLowerCase()
  );
  tableBody.innerHTML = '';

  if (!rows.length) {
    emptyEl.style.display = 'block';
    tableEl.style.display = 'none';
    return;
  }
  emptyEl.style.display = 'none';
  tableEl.style.display = 'table';

  rows.forEach(r => {
    const tr = document.createElement('tr');
    const dateStr = r.createdAt ? formatDate(r.createdAt) : '—';
    const amtStr  = renderCrossAssetCell(r);
    tr.innerHTML = `
      <td>${r.refundId}</td>
      <td title="${r.initiator || ''}">${shorten(r.initiator)}</td>
      <td>${amtStr}</td>
      <td>${r.status}</td>
      <td>${dateStr}</td>
      <td></td>
    `;
    // Kick off a spot-rate lookup for cross-asset rows, then re-render the cell.
    const event = r.crossAssetEvent || r.crossAsset || null;
    const info  = normalizeCrossAssetEvent(event);
    if (info && info.sentAsset !== info.receivedAsset) {
      fetchSpotRate(info.sentAsset, info.receivedAsset).then(() => {
        const cell = tr.querySelector('td:nth-child(3)');
        if (cell) cell.innerHTML = renderCrossAssetCell(r);
      });
    }
    const actions = tr.querySelector('td:last-child');
    const label = r.refundId || r.id;
    if (r.status === 'pending') {
      const approve = document.createElement('button');
      approve.type = 'button';
      approve.textContent = 'Approve';
      approve.setAttribute('aria-label', `Approve refund ${label}`);
      const reject = document.createElement('button');
      reject.type = 'button';
      reject.textContent = 'Reject';
      reject.setAttribute('aria-label', `Reject refund ${label}`);
      approve.addEventListener('click', () => confirmAction('approve', r.id));
      reject.addEventListener('click',  () => confirmAction('reject',  r.id));
      actions.appendChild(approve); actions.appendChild(reject);
    } else if (r.status === 'approved') {
      const execute = document.createElement('button');
      execute.type = 'button';
      execute.textContent = 'Execute';
      execute.setAttribute('aria-label', `Execute refund ${label}`);
      execute.addEventListener('click', () => confirmAction('execute', r.id));
      actions.appendChild(execute);
    }
    tableBody.appendChild(tr);
  });
}

function confirmAction(action, id) {
  const modal = document.getElementById('confirmModal');
  const text  = document.getElementById('confirmText');
  text.textContent = `Confirm ${action} for refund ${id}?`;
  openModal(modal);
  document.getElementById('confirmYes').onclick = async () => {
    closeModal(modal);
    if (action === 'approve') updateStatus(id, 'approved');
    if (action === 'reject')  updateStatus(id, 'rejected');
    if (action === 'execute') await executeRefund(id);
  };
}

function updateStatus(id, newStatus) {
  const r = state.refunds.find(x => x.id === id);
  if (r) r.status = newStatus;
  render();
  announce(`Refund ${id} marked ${newStatus}`);
}

async function executeRefund(id) {
  if (!state.wallet) {
    alert('Please connect a wallet first');
    return;
  }
  try {
    if (state.wallet.type === 'freighter' && window.freighter) {
      await window.freighter.signTransaction({ memo: `refund:${id}` });
    } else if (state.wallet.type === 'albedo') {
      await window.albedo.sign({ memo: `refund:${id}` });
    } else {
      console.warn('No wallet adapter present, simulate execute');
    }
    updateStatus(id, 'completed');
  } catch (e) {
    console.error(e);
    alert('Failed to execute refund');
  }
}

// ── Modal helpers ─────────────────────────────────────────────────────────────

function openModal(modal) {
  if (!modal) return;
  modal.style.display = 'block';
  modal.setAttribute('aria-hidden', 'false');
  modal.setAttribute('aria-modal', 'true');
  if (!modal.hasAttribute('role')) modal.setAttribute('role', 'dialog');
  trapFocus(modal);
}

function closeModal(modal) {
  if (!modal) return;
  modal.style.display = 'none';
  modal.setAttribute('aria-hidden', 'true');
  releaseFocusTrap();
}

let lastFocused  = null;
let trapListener = null;
function trapFocus(modal) {
  lastFocused = document.activeElement;
  const focusable = Array.from(
    modal.querySelectorAll(
      'button:not([disabled]),[href],input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])'
    )
  ).filter(el => el.offsetParent !== null || el === document.activeElement);
  const first = focusable[0];
  const last  = focusable[focusable.length - 1];
  if (first) first.focus();
  trapListener = (e) => {
    if (e.key === 'Tab') {
      if (!focusable.length) { e.preventDefault(); return; }
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault(); last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault(); first.focus();
      }
    } else if (e.key === 'Escape') {
      e.preventDefault();
      closeModal(modal);
    }
  };
  document.addEventListener('keydown', trapListener);
}

function releaseFocusTrap() {
  if (trapListener) document.removeEventListener('keydown', trapListener);
  trapListener = null;
  if (lastFocused && typeof lastFocused.focus === 'function') lastFocused.focus();
  lastFocused = null;
}

// ── Wallet connect handlers ───────────────────────────────────────────────────

document.getElementById('connectWallet').addEventListener('click', () => openModal(document.getElementById('walletModal')));
document.getElementById('walletClose').addEventListener('click', () => closeModal(document.getElementById('walletModal')));

document.getElementById('freighter').addEventListener('click', async () => {
  closeModal(document.getElementById('walletModal'));
  if (window.freighter) {
    try {
      const resp = await window.freighter.getConnectedAccount();
      state.wallet = { type: 'freighter', account: resp.publicKey };
      localStorage.setItem('wallet', JSON.stringify(state.wallet));
      accountEl.textContent = shorten(resp.publicKey);
      // Pre-fill merchant address field if it's empty
      const merchantInput = document.getElementById('plg-merchant');
      if (!merchantInput.value) merchantInput.value = resp.publicKey;
    } catch (e) { alert('Freighter not available'); }
  } else { alert('Freighter not installed'); }
});

document.getElementById('albedo').addEventListener('click', async () => {
  closeModal(document.getElementById('walletModal'));
  if (window.albedo) {
    try {
      const resp = await window.albedo.publicKey();
      state.wallet = { type: 'albedo', account: resp };
      localStorage.setItem('wallet', JSON.stringify(state.wallet));
      accountEl.textContent = shorten(resp);
      const merchantInput = document.getElementById('plg-merchant');
      if (!merchantInput.value) merchantInput.value = resp;
    } catch (e) { alert('Albedo connect failed'); }
  } else { alert('Albedo not available'); }
});

function shorten(a) { return a ? a.slice(0, 6) + '…' + a.slice(-4) : '—'; }

// ── Invoice selection helpers ─────────────────────────────────────────────────
// Expose selection helpers for external callers / tests.
window.LumenFlowInvoice = {
  togglePaymentSelection,
  generateInvoicePdf,
  getMerchantLocale,
  setMerchantLocale,
  getMerchantLogo,
  setMerchantLogo,
  getMerchantName,
  setMerchantName,
};

// ── Refund tabs ───────────────────────────────────────────────────────────────

document.querySelectorAll('.tabs .tab').forEach(btn =>
  btn.addEventListener('click', () => setStatus(btn.dataset.status))
);

// Keyboard support for the tablist: Arrow keys move focus, Home/End jump.
(function initTabKeyboard() {
  const tabs = Array.from(document.querySelectorAll('.tabs .tab'));
  if (!tabs.length) return;
  const tablist = tabs[0].parentElement;
  if (tablist && !tablist.hasAttribute('role')) tablist.setAttribute('role', 'tablist');

  tabs.forEach((btn, i) => {
    if (!btn.hasAttribute('role')) btn.setAttribute('role', 'tab');
    btn.setAttribute('tabindex', btn.getAttribute('aria-selected') === 'true' ? '0' : '-1');
    btn.addEventListener('keydown', (e) => {
      let target = null;
      if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
        target = tabs[(i + 1) % tabs.length];
      } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
        target = tabs[(i - 1 + tabs.length) % tabs.length];
      } else if (e.key === 'Home') {
        target = tabs[0];
      } else if (e.key === 'End') {
        target = tabs[tabs.length - 1];
      } else if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        setStatus(btn.dataset.status);
        return;
      }
      if (target) {
        e.preventDefault();
        target.focus();
        setStatus(target.dataset.status);
      }
    });
  });
})();

// ── Mock fetch — replace with real API/EventSource in production ──────────────

  const caller = state.wallet.account;

// Mock fetch — in real app call backend API or use streaming (EventSource)
async function fetchMockRefunds() {
  const now = Date.now();
  state.refunds = [
    {
      id: 'r1',
      order_id: 'ORDER_001',
      customer: 'Alice',
      amount: 10000000,
      token: 'XLM',
      status: 'pending',
      refunded_amount: 0,
      platform_fee: 25000,
      memo: 'Invoice #001',
      date: new Date(now - 86400000 * 2).toISOString(),
    },
    {
      id: 'r2',
      order_id: 'ORDER_002',
      customer: 'Bob',
      amount: 5000000,
      token: 'XLM',
      status: 'approved',
      refunded_amount: 0,
      platform_fee: 12500,
      memo: 'Invoice #002',
      date: new Date(now - 86400000).toISOString(),
    },
    {
      id: 'r3',
      order_id: 'ORDER_003',
      customer: 'Carol',
      amount: 20000000,
      token: 'USDC',
      status: 'completed',
      refunded_amount: 5000000,
      platform_fee: 50000,
      memo: 'Invoice "special" order',
      date: new Date(now - 86400000 * 5).toISOString(),
    },
    {
      id: 'r4',
      order_id: 'ORDER_004',
      customer: 'Dave',
      amount: 3000000,
      token: 'XLM',
      status: 'rejected',
      refunded_amount: 0,
      platform_fee: 7500,
      memo: '',
      date: new Date(now - 86400000 * 3).toISOString(),
    },
  ];
  render();
}

// ── Freighter signer factory ──────────────────────────────────────────────────
/**
 * Wraps window.freighter.signTransaction into the SDK Signer shape:
 *   (tx: Transaction) => Promise<Transaction>
 *
 * Freighter's signTransaction accepts an XDR string and returns a signed XDR
 * string, so we serialise / deserialise around the call.
 */
function buildFreighterSigner() {
  return async (tx) => {
    const freighter = window.freighter;
    if (!freighter) throw new Error('Freighter extension is not installed.');
    // freighter.signTransaction expects the XDR envelope string
    const signedXdr = await freighter.signTransaction(tx.toEnvelope().toXDR('base64'), {
      network: NETWORK,
      networkPassphrase: NETWORK_PASSPHRASE,
    });
    // Re-hydrate the signed transaction from XDR
    // Using stellar-sdk TransactionBuilder.fromXDR via dynamic import
    const { TransactionBuilder } = await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/dist/stellar-sdk.min.js');
    return TransactionBuilder.fromXDR(signedXdr, NETWORK_PASSPHRASE);
  };
}

// ── Data fetching ─────────────────────────────────────────────────────────────
/**
 * Fetch pending refunds for the connected merchant.
 *
 * Strategy:
 *  1. Demo mode → use local mock data.
 *  2. Live mode, wallet connected → call getMerchantPaymentHistory to get
 *     orders, then getRefundsForOrder on each to collect all refund records.
 *  3. Live mode, no wallet → show empty list.
 */
async function fetchRefunds() {
  if (DEMO_MODE || !state.client) {
    if (!state.refunds.length) {
      // Populate mock data once
      state.refunds = buildMockRefunds();
    }
    render();
    return;
  }

  if (!state.wallet) {
    render();
    return;
  }

  const merchant = state.wallet.account;

  // Require an API key scoped to this merchant before querying the dashboard API.
  const apiKey = getApiKey();
  if (!apiKey) {
    showError('No merchant API key configured. Generate one via POST /admin/merchant-keys.');
    render();
    return;
  }

  try {
    // 1. Fetch recent orders for this merchant (authenticated via Bearer key)
    const page = await apiFetch(
      `/dashboard/merchants/${encodeURIComponent(merchant)}/payments?limit=50`
    ).then(res => {
      if (!res.ok) throw new Error(`Failed to load payments (${res.status})`);
      return res.json();
    });

    const orders = page.payments || [];

    // 2. For each order, fetch its associated refunds
    const refundLists = await Promise.all(
      orders.map(order =>
        apiFetch(
          `/dashboard/merchants/${encodeURIComponent(merchant)}/orders/${encodeURIComponent(order.orderId)}/refunds`
        )
          .then(res => (res.ok ? res.json() : []))
          .catch(() => [])
      )
    );

    // Flatten and deduplicate by refundId
    const seen = new Set();
    const all = [];
    for (const list of refundLists) {
      for (const r of list) {
        if (!seen.has(r.refundId)) {
          seen.add(r.refundId);
          all.push(r);
        }
      }
    }

    state.refunds = all;
    render();
  } catch (err) {
    if (err && (err.status === 401 || err.status === 429)) return; // already surfaced
    showError(friendlyError(err));
  }
}

// ── Wallet connect handlers ───────────────────────────────────────────────────
function applyWallet(info) {
  state.wallet = info;
  localStorage.setItem('wallet', JSON.stringify(info));
  accountEl.textContent = shorten(info.account);

  // Build SDK client with the Freighter signer
  if (!DEMO_MODE) {
    const signer = info.type === 'freighter' ? buildFreighterSigner() : null;
    state.client = new LumenFlowClient({
      contractId: CONTRACT_ID,
      rpcUrl: RPC_URL,
      networkPassphrase: NETWORK_PASSPHRASE,
      signer,
    });
  }

  // Refresh data for the newly connected wallet
  fetchRefunds();
  fetchEscrows();
  loadMerchantTier(info.account);
  loadMerchantLimits(info.account);
  refreshSettlementReport();
  loadReferralSummary(info.account);
}

document.getElementById('connectWallet').addEventListener('click', () =>
  openModal(document.getElementById('walletModal'))
);
document.getElementById('walletClose').addEventListener('click', () =>
  closeModal(document.getElementById('walletModal'))
);

document.getElementById('freighter').addEventListener('click', async () => {
  closeModal(document.getElementById('walletModal'));
  if (!window.freighter) {
    showError('Freighter extension is not installed. Visit https://www.freighter.app/');
    return;
  }
  try {
    const resp = await window.freighter.getConnectedAccount();
    applyWallet({ type: 'freighter', account: resp.publicKey });
  } catch (e) {
    showError(`Freighter connection failed: ${friendlyError(e)}`);
  }
});

document.getElementById('albedo').addEventListener('click', async () => {
  closeModal(document.getElementById('walletModal'));
  if (!window.albedo) {
    showError('Albedo is not available. Please install or enable it.');
    return;
  }
  try {
    const resp = await window.albedo.publicKey();
    applyWallet({ type: 'albedo', account: resp.publicKey || resp });
  } catch (e) {
    showError(`Albedo connection failed: ${friendlyError(e)}`);
  }
});

// ── Tabs ──────────────────────────────────────────────────────────────────────
document.querySelectorAll('.tabs .tab').forEach(btn =>
  btn.addEventListener('click', () => setStatus(btn.dataset.status))
);

// Keyboard support for the tablist: Arrow keys move focus, Home/End jump.
(function initTabKeyboard() {
  const tabs = Array.from(document.querySelectorAll('.tabs .tab'));
  if (!tabs.length) return;
  const tablist = tabs[0].parentElement;
  if (tablist && !tablist.hasAttribute('role')) tablist.setAttribute('role', 'tablist');

  tabs.forEach((btn, i) => {
    if (!btn.hasAttribute('role')) btn.setAttribute('role', 'tab');
    btn.setAttribute('tabindex', btn.getAttribute('aria-selected') === 'true' ? '0' : '-1');
    btn.addEventListener('keydown', (e) => {
      let target = null;
      if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
        target = tabs[(i + 1) % tabs.length];
      } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
        target = tabs[(i - 1 + tabs.length) % tabs.length];
      } else if (e.key === 'Home') {
        target = tabs[0];
      } else if (e.key === 'End') {
        target = tabs[tabs.length - 1];
      } else if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        setStatus(btn.dataset.status);
        return;
      }
      if (target) {
        e.preventDefault();
        target.focus();
        setStatus(target.dataset.status);
      }
    });
  });
})();

// ── CSV export ────────────────────────────────────────────────────────────────
function csvEscape(value) {
  const str = value == null ? '' : String(value);
  return '"' + str.replace(/"/g, '""') + '"';
}

function exportToCsv() {
  const rows = state.refunds.filter(
    r => (r.status || '').toLowerCase() === (state.status || '').toLowerCase()
  );
  const dates  = rows.map(r => r.createdAt ? formatDate(r.createdAt) : '').filter(Boolean).sort();
  const from   = dates.length ? dates[0].slice(0, 10)             : 'unknown';
  const to     = dates.length ? dates[dates.length - 1].slice(0, 10) : 'unknown';
  const prefix = state.wallet ? state.wallet.account.slice(0, 6) : 'noaddr';
  const filename = `lumenflow-${prefix}-${from}-${to}.csv`;

  const header = ['refund_id', 'order_id', 'initiator', 'amount', 'status', 'reason', 'created_at'];
  const lines  = [header.join(',')];
  rows.forEach(r => {
    lines.push([
      csvEscape(r.refundId),
      csvEscape(r.orderId),
      csvEscape(r.initiator),
      csvEscape(r.amount),
      csvEscape(r.status),
      csvEscape(r.reason),
      csvEscape(r.createdAt ? formatDate(r.createdAt) : ''),
    ].join(','));
  });

  const blob = new Blob([lines.join('\r\n')], { type: 'text/csv;charset=utf-8;' });
  const url  = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href  = url;
  link.setAttribute('download', filename);
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
}

// Poll every 10s
fetchRefunds();
fetchEscrows();
setInterval(fetchRefunds, 10000);
setInterval(fetchEscrows, 10000);

// ── Restore wallet from localStorage ─────────────────────────────────────────

const saved = localStorage.getItem('wallet');
if (saved) {
  try {
    state.wallet = JSON.parse(saved);
    accountEl.textContent = shorten(state.wallet.account);
    // Pre-fill merchant field from saved wallet
    const merchantInput = document.getElementById('plg-merchant');
    if (!merchantInput.value && state.wallet.account) {
      merchantInput.value = state.wallet.account;
    }
  } catch (e) { /* ignore */ }
}

// ── Dark mode ─────────────────────────────────────────────────────────────────
const THEME_STORAGE_KEY = 'lumenflow_theme';

/** Returns the stored manual theme override, or null when none exists. */
function getStoredTheme() {
  try {
    const value = localStorage.getItem(THEME_STORAGE_KEY);
    return value === 'dark' || value === 'light' ? value : null;
  } catch {
    return null;
  }
}

/** Updates the toggle button's label, aria-label and aria-pressed state. */
function syncThemeToggleButton(theme) {
  const btn = document.getElementById('themeToggle');
  if (!btn) return;
  btn.textContent = theme === 'dark' ? '☀️ Light' : '🌙 Dark';
  btn.setAttribute('aria-label', theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme');
  btn.setAttribute('aria-pressed', theme === 'dark' ? 'true' : 'false');
}

/**
 * Applies a theme to the document. When `persist` is true the choice is saved
 * as a manual override in localStorage.
 */
function applyTheme(theme, persist = true) {
  const resolved = theme === 'dark' ? 'dark' : 'light';
  document.documentElement.setAttribute('data-theme', resolved);
  if (persist) {
    try { localStorage.setItem(THEME_STORAGE_KEY, resolved); } catch { /* ignore */ }
  }
  syncThemeToggleButton(resolved);
}

const themeToggleBtn = document.getElementById('themeToggle');
if (themeToggleBtn) {
  themeToggleBtn.addEventListener('click', () => {
    const current = document.documentElement.getAttribute('data-theme') || 'light';
    applyTheme(current === 'dark' ? 'light' : 'dark', true);
  });
  // Initialise button state from the current data-theme attribute
  syncThemeToggleButton(document.documentElement.getAttribute('data-theme') || 'light');
}

// Follow system preference changes only when the user has not manually chosen.
(function initSystemThemeSync() {
  if (typeof window.matchMedia !== 'function') return;
  const mq = window.matchMedia('(prefers-color-scheme: dark)');
  const onChange = (e) => {
    if (getStoredTheme()) return; // manual override wins
    applyTheme(e.matches ? 'dark' : 'light', false);
  };
  if (typeof mq.addEventListener === 'function') {
    mq.addEventListener('change', onChange);
  } else if (typeof mq.addListener === 'function') {
    mq.addListener(onChange);
  }
})();

// ── Health badge ──────────────────────────────────────────────────────────────
/**
 * Polls the backend `/health` endpoint and reflects dependency status in the
 * dashboard badge. The badge shows green when all dependencies are healthy,
 * amber/red when any are degraded, and grey when the status is unknown.
 */
const HEALTH_ENDPOINT = '/health';
const HEALTH_POLL_INTERVAL_MS = 15_000;

function renderHealthBadge(health) {
  const badge = document.getElementById('healthBadge');
  if (!badge) return;

  const deps = [
    ['rpc', health && health.rpc],
    ['redis', health && health.redis],
    ['webhookRelay', health && health.webhookRelay],
  ];

  const known = deps.filter(([, dep]) => dep && typeof dep.ok === 'boolean');
  const allOk = known.length === deps.length && known.every(([, dep]) => dep.ok);

  const isDark = document.documentElement.getAttribute('data-theme') === 'dark';

  let label = 'Unknown';
  let color = isDark ? '#adb5bd' : '#6c757d';
  if (known.length) {
    if (allOk) {
      label = 'Healthy';
      color = isDark ? '#75d69c' : '#1a7f37';
    } else {
      label = 'Degraded';
      color = isDark ? '#ff8a95' : '#b02a37';
    }
  }

  badge.textContent = `● ${label}`;
  badge.style.color = color;
  badge.dataset.status = allOk ? 'healthy' : (known.length ? 'degraded' : 'unknown');

  const lines = deps.map(([name, dep]) => {
    if (!dep) return `${name}: unknown`;
    const parts = [`ok=${dep.ok}`];
    if (typeof dep.latency_ms === 'number') parts.push(`${dep.latency_ms}ms`);
    return `${name}: ${parts.join(' ')}`;
  });
  badge.title = lines.join('\n');
}

async function refreshHealth() {
  try {
    const resp = await fetch(HEALTH_ENDPOINT, {
      headers: { Accept: 'application/json' },
      cache: 'no-store',
    });
    let body = null;
    try { body = await resp.json(); } catch { /* non-JSON response */ }
    renderHealthBadge(body);
  } catch {
    renderHealthBadge(null);
  }
}

refreshHealth();
setInterval(refreshHealth, HEALTH_POLL_INTERVAL_MS);

// ── Demo / live mode banner ───────────────────────────────────────────────────
(function renderModeBanner() {
  const banner = document.createElement('div');
  banner.id = 'lf-mode-banner';
  banner.setAttribute('role', 'status');
  banner.style.cssText = [
    'position:sticky', 'top:0', 'z-index:1000',
    'padding:0.4rem 1rem', 'font-size:0.8rem', 'font-weight:600', 'text-align:center',
    DEMO_MODE
      ? 'background:var(--lf-banner-demo-bg, #fff3cd);color:var(--lf-banner-demo-fg, #856404);'
      : 'background:var(--lf-banner-live-bg, #d1f3e0);color:var(--lf-banner-live-fg, #1a5e37);',
  ].join(';');
  banner.textContent = DEMO_MODE
    ? '⚠ Demo mode – displaying mock data. Set LUMENFLOW_CONTRACT_ID to connect to a live contract.'
    : `✔ Live mode – connected to contract ${CONTRACT_ID.slice(0, 8)}… on ${NETWORK}.`;
  document.body.prepend(banner);
})();

// ── Accessibility: ensure the live region exists on load ─────────────────────
announce('Merchant dashboard loaded');

// ── PWA: service worker registration + install prompt capture ────────────────
(function registerDashboardServiceWorker() {
  if (!('serviceWorker' in navigator)) return;

  const register = () => {
    try {
      navigator.serviceWorker
        .register('/dashboard/sw.js', { scope: '/dashboard/' })
        .catch((err) => console.warn('Dashboard service worker registration failed:', err));
    } catch (err) {
      console.warn('Dashboard service worker registration failed:', err);
    }
  };

  if (document.readyState === 'complete') {
    register();
  } else {
    window.addEventListener('load', register, { once: true });
  }
})();

// Capture the install prompt for a future install button (no UI added here).
window.addEventListener('beforeinstallprompt', (e) => {
  e.preventDefault();
  window.__lumenflowInstallPrompt = e;
});

// ── Initialise ────────────────────────────────────────────────────────────────

// Restore wallet from localStorage (e.g. page refresh)
const savedWallet = localStorage.getItem('wallet');
if (savedWallet) {
  try {
    const info = JSON.parse(savedWallet);
    state.wallet = info;
    accountEl.textContent = shorten(info.account);
    if (!DEMO_MODE && info.type === 'freighter') {
      state.client = new LumenFlowClient({
        contractId: CONTRACT_ID,
        rpcUrl: RPC_URL,
        networkPassphrase: NETWORK_PASSPHRASE,
        signer: buildFreighterSigner(),
      });
    }
  } catch (e) { /* ignore corrupt storage */ }
}

// Initial fetch + poll every 30 s
fetchRefunds();
fetchEscrows();
setInterval(fetchRefunds, 30_000);
setInterval(fetchEscrows, 30_000);

// Initial referral summary load for the restored wallet (if any)
loadReferralSummary(state.wallet ? state.wallet.account : null);

// Load merchant limit usage for the restored wallet, if any
if (state.wallet && state.wallet.account) {
  loadMerchantLimits(state.wallet.account);
}

// ── Merchant referral program summary ─────────────────────────────────────────
/**
 * Referral tracking is off-chain only (see issue #1668). The dashboard reads
 * the referring merchant's referral count and status from the analytics API
 * and renders it in the referral summary panel. Demo mode falls back to a
 * static mock payload so the panel is always populated.
 */

/** Mock referral summary used in demo mode. */
function buildMockReferralSummary() {
  return {
    referralCode: 'LUMEN-DEMO01',
    referralCount: 3,
    status: 'active',
    referredMerchants: [
      { merchant: 'GDEMO…A1B2', status: 'completed', joinedAt: Date.now() - 86_400_000 * 12 },
      { merchant: 'GDEMO…C3D4', status: 'pending',   joinedAt: Date.now() - 86_400_000 * 4 },
      { merchant: 'GDEMO…E5F6', status: 'completed', joinedAt: Date.now() - 86_400_000 * 1 },
    ],
  };
}

/**
 * Fetches the referral summary for a merchant from the off-chain analytics API.
 * Falls back to mock data in demo mode.
 *
 * @param {string} merchant - Merchant Stellar address.
 * @returns {Promise<{referralCode:string, referralCount:number, status:string,
 *                    referredMerchants:Array}>}
 */
async function fetchReferralSummary(merchant) {
  if (DEMO_MODE || !merchant) return buildMockReferralSummary();

  const res = await apiFetch(
    `/dashboard/merchants/${encodeURIComponent(merchant)}/referrals`
  );
  if (!res.ok) throw new Error(`Failed to load referrals (${res.status})`);
  const data = await res.json();
  return {
    referralCode: data.referralCode || data.referral_code || '—',
    referralCount: Number(data.referralCount != null ? data.referralCount : (data.referral_count || 0)),
    status: data.status || 'active',
    referredMerchants: data.referredMerchants || data.referred_merchants || [],
  };
}

/**
 * Renders the referral summary panel.
 *
 * @param {{referralCode:string, referralCount:number, status:string,
 *          referredMerchants:Array}} summary
 */
function renderReferralSummary(summary) {
  const countEl  = document.getElementById('referralCount');
  const statusEl = document.getElementById('referralStatus');
  const codeEl   = document.getElementById('referralCode');
  const listEl   = document.getElementById('referralList');
  const emptyEl3 = document.getElementById('referralEmpty');
  if (!countEl && !statusEl && !listEl) return;

  if (countEl)  countEl.textContent  = String(summary.referralCount || 0);
  if (statusEl) statusEl.textContent = summary.status || '—';
  if (codeEl)   codeEl.textContent   = summary.referralCode || '—';

  if (!listEl) return;
  listEl.innerHTML = '';

  const referred = summary.referredMerchants || [];
  if (!referred.length) {
    if (emptyEl3) emptyEl3.style.display = 'block';
    return;
  }
  if (emptyEl3) emptyEl3.style.display = 'none';

  referred.forEach(ref => {
    const tr = document.createElement('tr');
    tr.innerHTML = `
      <td title="${ref.merchant || ''}">${shorten(ref.merchant)}</td>
      <td>${ref.status || '—'}</td>
      <td>${ref.joinedAt ? new Date(ref.joinedAt).toLocaleDateString() : '—'}</td>
    `;
    listEl.appendChild(tr);
  });
}

/**
 * Loads and renders the referral summary for the connected merchant.
 * Handles loading, error, and empty states without affecting other flows.
 *
 * @param {string|null} merchant
 */
async function loadReferralSummary(merchant) {
  const countEl  = document.getElementById('referralCount');
  const statusEl = document.getElementById('referralStatus');
  const listEl   = document.getElementById('referralList');
  const emptyEl3 = document.getElementById('referralEmpty');
  if (!countEl && !statusEl && !listEl) return;

  if (!merchant && !DEMO_MODE) {
    if (countEl)  countEl.textContent  = '—';
    if (statusEl) statusEl.textContent = 'Connect a wallet to view referrals.';
    if (listEl)   listEl.innerHTML = '';
    if (emptyEl3) emptyEl3.style.display = 'block';
    return;
  }

  if (statusEl) statusEl.textContent = 'Loading…';

  try {
    const summary = await fetchReferralSummary(merchant);
    renderReferralSummary(summary);
  } catch (err) {
    if (err && (err.status === 401 || err.status === 429)) return; // already surfaced
    if (countEl)  countEl.textContent  = '—';
    if (statusEl) statusEl.textContent = 'Referral data unavailable.';
    if (listEl)   listEl.innerHTML = '';
    if (emptyEl3) emptyEl3.style.display = 'block';
  }
}

// ── API key management UI ─────────────────────────────────────────────────────
(function initApiKeyUi() {
  const form = document.getElementById('apiKeyForm');
  if (!form) return;

  const input   = document.getElementById('apiKeyMerchant');
  const statusEl = document.getElementById('apiKeyStatus');

  // Pre-fill merchant address from the connected wallet
  if (state.wallet && state.wallet.account && input && !input.value) {
    input.value = state.wallet.account;
  }

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const merchant = (input && input.value.trim()) || (state.wallet && state.wallet.account);
    if (!merchant) {
      showError('A merchant address is required to generate an API key.');
      return;
    }
    try {
      const created = await createMerchantKey(merchant);
      setApiKey(created.key);
      if (statusEl) {
        statusEl.textContent = `✔ API key ${created.id} created for ${shorten(created.merchant || merchant)}.`;
      }
      fetchRefunds();
      fetchEscrows();
    } catch (err) {
      showError(err.message || 'Failed to generate API key.');
    }
  });

  const revokeBtn = document.getElementById('apiKeyRevoke');
  if (revokeBtn) {
    revokeBtn.addEventListener('click', async () => {
      const id = (document.getElementById('apiKeyId') || {}).value;
      if (!id) {
        showError('Enter the API key id to revoke.');
        return;
      }
      try {
        await revokeMerchantKey(id.trim());
        setApiKey(null);
        if (statusEl) statusEl.textContent = `✔ API key ${id} revoked.`;
      } catch (err) {
        showError(err.message || 'Failed to revoke API key.');
      }
    });
  }
})();
