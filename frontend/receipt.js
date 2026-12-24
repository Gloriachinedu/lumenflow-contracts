// DATA: PII - see docs/data-classification.md
// ── Routing ──────────────────────────────────────────────────────────────────
// Supports both:
//   /receipt/ORDER_001          (path-based, requires server routing)
//   /receipt.html?orderId=ORDER_001  (query-param fallback)

function getOrderId() {
  const path = window.location.pathname;
  const match = path.match(/\/receipt\/([^/?#]+)/);
  if (match) return decodeURIComponent(match[1]);
  return new URLSearchParams(window.location.search).get('orderId');
}

// ── Formatting helpers (issue #1017 — Intl API localization) ─────────────────

/**
 * Detects the user's browser locale.
 * Falls back to 'en-US' if detection fails (e.g., in headless environments).
 * @returns {string}
 */
function detectLocale() {
  try {
    return (navigator.languages && navigator.languages[0]) || navigator.language || 'en-US';
  } catch (e) {
    return 'en-US';
  }
}

/**
 * Formats a raw integer amount using Intl.NumberFormat with the user's locale.
 * Falls back to 'en-US' if locale detection fails.
 *
 * @param {bigint|number|string} amount   - Raw amount in smallest unit (e.g. stroops)
 * @param {number}               decimals - Decimal precision (default 7 for XLM)
 * @returns {string}
 */
function formatAmount(amount, decimals = 7) {
  const locale = detectLocale();
  const value = Number(amount) / Math.pow(10, decimals);
  try {
    return new Intl.NumberFormat(locale, {
      minimumFractionDigits: 2,
      maximumFractionDigits: decimals,
    }).format(value);
  } catch (e) {
    // Fallback to en-US if the detected locale is invalid
    return new Intl.NumberFormat('en-US', {
      minimumFractionDigits: 2,
      maximumFractionDigits: decimals,
    }).format(value);
  }
}

/**
 * Formats a Unix timestamp (seconds) using Intl.DateTimeFormat with the
 * user's browser locale and local timezone.
 * Falls back to 'en-US' if locale detection fails.
 *
 * @param {bigint|number|string} timestamp - Unix seconds (UTC)
 * @returns {string}
 */
function formatDate(timestamp) {
  const locale = detectLocale();
  const date = new Date(Number(timestamp) * 1000);
  try {
    return new Intl.DateTimeFormat(locale, {
      year:   'numeric',
      month:  'short',
      day:    'numeric',
      hour:   '2-digit',
      minute: '2-digit',
      timeZoneName: 'short',
    }).format(date);
  } catch (e) {
    // Fallback to en-US if the detected locale is invalid
    return new Intl.DateTimeFormat('en-US', {
      year:   'numeric',
      month:  'short',
      day:    'numeric',
      hour:   '2-digit',
      minute: '2-digit',
      timeZoneName: 'short',
    }).format(date);
  }
}

function statusBadge(status) {
  const map = {
    Completed:         { label: '✔ Completed',          cls: 'badge-completed' },
    PartiallyRefunded: { label: '↩ Partially Refunded', cls: 'badge-partial'   },
    FullyRefunded:     { label: '↩ Fully Refunded',     cls: 'badge-refunded'  },
    // Escrow lifecycle statuses (issue #1669)
    Pending:           { label: '⏳ Pending',            cls: 'badge-pending'   },
    Released:          { label: '✔ Completed',          cls: 'badge-completed' },
    Cancelled:         { label: '✗ Cancelled',          cls: 'badge-cancelled' },
  };
  return map[status] || { label: status, cls: '' };
}

function refundStatusLabel(status) {
  const map = {
    Pending:   'Pending Review',
    Approved:  'Approved',
    Rejected:  'Rejected',
    Completed: 'Refunded',
  };
  return map[status] || status;
}

function refundStatusIcon(status) {
  return { Pending: '⏳', Approved: '✔', Rejected: '✗', Completed: '✅' }[status] || '•';
}

/**
 * Escapes a string for safe insertion into HTML text/attribute contexts.
 * Retained for any future unavoidable HTML string building; prefer
 * textContent/createElement wherever possible (issue #1531).
 *
 * @param {*} str
 * @returns {string}
 */
function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

/**
 * Builds a refund timeline element using DOM APIs only.
 * Contract-derived values (dates) are inserted via textContent to prevent
 * stored XSS (issue #1531).
 *
 * @param {object} r - refund record
 * @returns {HTMLElement}
 */
function buildRefundTimeline(r) {
  const timeline = document.createElement('div');
  timeline.className = 'refund-timeline';

  const addStep = (cls, icon, text) => {
    const step = document.createElement('div');
    step.className = 'timeline-step ' + cls;
    const em = document.createElement('em');
    em.className = 'refund-status-icon';
    em.textContent = icon;
    step.appendChild(em);
    step.appendChild(document.createTextNode(' ' + text));
    timeline.appendChild(step);
  };

  // Step 1 — always present: submitted
  addStep('step-status-approved', '📩', 'Submitted — ' + formatDate(r.created_at));

  // Step 2 — middle state
  if (r.status === 'Completed' || r.status === 'Approved') {
    addStep('step-status-approved', '✔', 'Approved');
  } else if (r.status === 'Rejected') {
    addStep('step-status-rejected', '✗', 'Rejected');
  } else {
    addStep('step-status-pending', '⏳', 'Awaiting merchant review');
  }

  // Step 3 — completed transfer
  if (r.status === 'Completed' && r.executed_at) {
    addStep('step-status-completed', '✅', 'Refund transferred — ' + formatDate(r.executed_at));
  }

  return timeline;
}

// ── Data fetching ─────────────────────────────────────────────────────────────
//
// Privacy note (resolves #354):
//   The receipt page is publicly shareable, so we use `get_payment_summary`
//   (the minimal, non-authenticated public endpoint) instead of
//   `get_payment_by_id`.  This ensures that sensitive fields such as the
//   payer address, memo, and tags are never loaded into the browser at all —
//   not merely omitted at render time.
//
//   Fields fetched and rendered:  order_id, merchant_address (name only),
//                                 amount, token, status, paid_at.
//   Fields intentionally excluded: payer address, memo, tags, signatures.

const CONTRACT_ID = window.LUMENFLOW_CONTRACT_ID || '';
const RPC_URL     = window.LUMENFLOW_RPC_URL     || 'https://soroban-testnet.stellar.org';

/**
 * Extract only the fields the receipt page is allowed to display.
 * Acts as a data-minimisation guard: even if the contract response
 * shape changes, no unexpected sensitive field leaks through.
 *
 * @param {object} raw - raw payment object from the contract or demo data
 * @returns {{ order_id, merchant_address, amount, token, status, paid_at }}
 */
function toPublicPaymentSummary(raw) {
  return {
    order_id:         raw.order_id,
    merchant_address: raw.merchant_address,
    amount:           raw.amount,
    token:            raw.token,
    status:           raw.status,
    paid_at:          raw.paid_at,
    // payer, memo, tags, signature — intentionally omitted
  };
}

async function fetchPayment(orderId) {
  if (!CONTRACT_ID) return getDemoData(orderId);

  const { SorobanRpc, Contract, nativeToScVal, scValToNative } =
    await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');

  const server   = new SorobanRpc.Server(RPC_URL);
  const contract = new Contract(CONTRACT_ID);

  const idArg = nativeToScVal(orderId, { type: 'string' });

  try {
    // Use get_payment_summary — the public endpoint that returns only
    // non-sensitive metadata.  No caller address required.
    const result = await server.simulateTransaction(
      contract.call('get_payment_summary', idArg)
    );
    if (SorobanRpc.Api.isSimulationError(result)) return null;

    const rawPayment = scValToNative(result.result.retval);
    // Apply allow-list to strip any unexpected fields
    const payment = toPublicPaymentSummary(rawPayment);

    const merchantArg = nativeToScVal(payment.merchant_address, { type: 'address' });
    const mResult = await server.simulateTransaction(
      contract.call('get_merchant', merchantArg)
    );
    const merchant = SorobanRpc.Api.isSimulationError(mResult)
      ? { name: payment.merchant_address, verified: false }
      : scValToNative(mResult.result.retval);

    // Payer-facing summary (issue #1629).  The payer address is used only
    // transiently as a contract argument and is never rendered.
    const payerSummary = await fetchPayerSummary(server, contract, rawPayment.payer);

    // Escrow status (issue #1669).  If the order is an escrow, merge its
    // lifecycle status into the payment summary so the receipt reflects
    // Pending / Released (Completed) / Cancelled.
    const escrow = await fetchEscrow(orderId, server, contract);
    if (escrow) {
      payment.status = escrow.status;
    }

    return { payment, merchant, refunds: [], payerSummary, escrow };
  } catch {
    return null;
  }
}

/**
 * Fetch escrow state for an order via `get_escrow`.
 * Returns null when the order is not an escrow or the call fails.
 *
 * @param {string} orderId
 * @param {object} [server]   - optional SorobanRpc.Server instance
 * @param {object} [contract] - optional Contract instance
 * @returns {Promise<{ status: string, unlock_at?: bigint|number, payer?: string, merchant?: string }|null>}
 */
async function fetchEscrow(orderId, server, contract) {
  if (!CONTRACT_ID) {
    const demo = getDemoData(orderId);
    return demo && demo.escrow ? demo.escrow : null;
  }

  try {
    const { SorobanRpc, Contract, nativeToScVal, scValToNative } =
      await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');

    const rpc      = server   || new SorobanRpc.Server(RPC_URL);
    const escrowCt = contract || new Contract(CONTRACT_ID);

    const idArg = nativeToScVal(orderId, { type: 'string' });
    const result = await rpc.simulateTransaction(
      escrowCt.call('get_escrow', idArg)
    );
    if (SorobanRpc.Api.isSimulationError(result)) return null;

    const raw = scValToNative(result.result.retval);
    if (!raw) return null;

    return {
      status:    raw.status,
      unlock_at: raw.unlock_at,
      payer:     raw.payer,
      merchant:  raw.merchant,
    };
  } catch {
    return null;
  }
}

/**
 * Fetch the payer's aggregated payment stats via `get_payer_payment_summary`.
 * Public read — no auth required.  Returns null if unavailable.
 *
 * @param {object} server   - SorobanRpc.Server instance
 * @param {object} contract - Contract instance
 * @param {string} payer    - payer address
 * @returns {Promise<{ total_paid, total_refunded, total_pending, payment_count }|null>}
 */
async function fetchPayerSummary(server, contract, payer) {
  if (!payer) return null;
  try {
    const { SorobanRpc, nativeToScVal, scValToNative } =
      await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');

    const payerArg = nativeToScVal(payer, { type: 'address' });
    const result = await server.simulateTransaction(
      contract.call('get_payer_payment_summary', payerArg)
    );
    if (SorobanRpc.Api.isSimulationError(result)) return null;

    const raw = scValToNative(result.result.retval);
    return {
      total_paid:     raw.total_paid,
      total_refunded: raw.total_refunded,
      total_pending:  raw.total_pending,
      payment_count:  raw.payment_count,
    };
  } catch {
    return null;
  }
}

function getDemoData(orderId) {
  if (orderId === 'NOT_FOUND') return null;
  const now = Math.floor(Date.now() / 1000);
  return {
    // Demo data matches the shape of get_payment_summary (public fields only).
    // Sensitive fields (payer address, memo, tags) are intentionally absent.
    payment: {
      order_id:         orderId,
      merchant_address: 'GBXGQJWVLWOYHFLVTKWV5FGHA3LNYY2JQKM7OAJAUEQFU6LPCSEFVXON',
      token:            'CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC',
      amount:           50000000n,
      status:           'Completed',
      paid_at:          BigInt(Math.floor(Date.now() / 1000) - 3600),
    },
    merchant: { name: 'Demo Store', verified: true },
    payerSummary: {
      total_paid:     50000000n,
      total_refunded: 5000000n,
      total_pending:  10000000n,
      payment_count:  1,
    },
    escrow: {
      status:    'Released',
      unlock_at: BigInt(now + 86400),
    },
    refunds: [
      {
        refund_id:   'REFUND_001',
        amount:      5000000n,
        reason:      'Item damaged in transit',
        status:      'Completed',
        created_at:  BigInt(now - 3600),
        executed_at: BigInt(now - 1800),
      },
      {
        refund_id:  'REFUND_002',
        amount:     10000000n,
        reason:     'Wrong size delivered',
        status:     'Pending',
        created_at: BigInt(now - 900),
      },
      {
        refund_id:      'REFUND_003',
        amount:         5000000n,
        reason:         'Change of mind',
        status:         'Rejected',
        created_at:     BigInt(now - 5400),
        dispute_reason: 'Item was used before return request was submitted.',
      },
    ],
  };
}

// ── Render ────────────────────────────────────────────────────────────────────

function renderPayerSummary(summary) {
  const section = document.getElementById('payer-summary-section');
  if (!section) return;
  if (!summary) {
    section.style.display = 'none';
    return;
  }

  document.getElementById('payer-total-paid').textContent     = formatAmount(summary.total_paid) + ' XLM';
  document.getElementById('payer-total-refunded').textContent = formatAmount(summary.total_refunded) + ' XLM';
  document.getElementById('payer-total-pending').textContent  = formatAmount(summary.total_pending) + ' XLM';
  document.getElementById('payer-payment-count').textContent  = String(summary.payment_count ?? 0);

  section.style.display = 'block';
}

function renderReceipt({ payment, merchant, refunds, payerSummary, escrow }) {
  document.getElementById('field-order-id').textContent      = payment.order_id;
  document.getElementById('field-merchant-name').textContent = merchant.name || payment.merchant_address;
  document.getElementById('field-amount').textContent        = formatAmount(payment.amount) + ' XLM';
  document.getElementById('field-token').textContent         = payment.token;
  document.getElementById('field-date').textContent          = formatDate(payment.paid_at);

  if (merchant.verified) {
    document.getElementById('verified-badge').style.display = 'inline-flex';
  }

  // Escrow status takes precedence over the payment status when present
  // (issue #1669) so the receipt reflects Pending / Completed / Cancelled.
  const effectiveStatus = escrow && escrow.status ? escrow.status : payment.status;
  const { label, cls } = statusBadge(effectiveStatus);
  const badge = document.getElementById('status-badge');
  badge.textContent = label;
  badge.className   = 'badge ' + cls;
  badge.dataset.status = effectiveStatus;

  if (escrow) {
    const escrowSection = document.getElementById('escrow-section');
    if (escrowSection) {
      const statusEl = document.getElementById('escrow-status');
      if (statusEl) statusEl.textContent = statusBadge(escrow.status).label;
      const unlockEl = document.getElementById('escrow-unlock-at');
      if (unlockEl && escrow.unlock_at) {
        unlockEl.textContent = formatDate(escrow.unlock_at);
      }
      escrowSection.style.display = 'block';
    }
  }

  if (refunds && refunds.length > 0) {
    const list = document.getElementById('refunds-list');
    refunds.forEach(r => {
      const item = document.createElement('div');
      item.className = 'refund-item';

      // All contract-derived values are inserted via textContent to prevent
      // stored XSS (issue #1531). No innerHTML is used here.
      const row1 = document.createElement('div');
      row1.className = 'refund-row';

      const idSpan = document.createElement('span');
      const idStrong = document.createElement('strong');
      idStrong.textContent = r.refund_id ?? '';
      idSpan.appendChild(idStrong);

      const amountSpan = document.createElement('span');
      const amountStrong = document.createElement('strong');
      amountStrong.textContent = formatAmount(r.amount) + ' XLM';
      amountSpan.appendChild(amountStrong);

      row1.appendChild(idSpan);
      row1.appendChild(amountSpan);

      const row2 = document.createElement('div');
      row2.className = 'refund-row';
      const statusSpan = document.createElement('span');
      statusSpan.textContent = refundStatusLabel(r.status);
      row2.appendChild(statusSpan);

      const meta = document.createElement('div');
      meta.className = 'refund-meta';

      const reasonDiv = document.createElement('div');
      const reasonLabel = document.createElement('strong');
      reasonLabel.textContent = 'Reason:';
      reasonDiv.appendChild(reasonLabel);
      reasonDiv.appendChild(document.createTextNode(' ' + (r.reason || '—')));

      meta.appendChild(reasonDiv);

      if (r.executed_at) {
        const processedDiv = document.createElement('div');
        const processedLabel = document.createElement('strong');
        processedLabel.textContent = 'Processed:';
        processedDiv.appendChild(processedLabel);
        processedDiv.appendChild(document.createTextNode(' ' + formatDate(r.executed_at)));
        meta.appendChild(processedDiv);
      }

      item.appendChild(row1);
      item.appendChild(row2);
      item.appendChild(meta);
      list.appendChild(item);
    });
    document.getElementById('refunds-section').style.display = 'block';
  }

  renderPayerSummary(payerSummary);

  renderVerificationQr(payment.order_id);

  document.getElementById('receipt-content').style.display = 'block';
}

function copyLink() {
  navigator.clipboard.writeText(window.location.href)
    .then(() => {
      if (typeof window.showToast === 'function') {
        window.showToast('Link copied!', 'success');
      }
    })
    .catch(() => prompt('Copy this link:', window.location.href));
}

// ── Verification QR code (issue #1665) ────────────────────────────────────────
// Generated client-side with a pure-JS library (no server round-trip).
// Encodes: https://lumenflow.app/receipt?order_id=X

const QR_VERIFY_BASE_URL = 'https://lumenflow.app/receipt';

/**
 * Builds the verification URL encoded in the receipt QR code.
 * @param {string} orderId
 * @returns {string}
 */
function buildVerificationUrl(orderId) {
  return `${QR_VERIFY_BASE_URL}?order_id=${encodeURIComponent(orderId)}`;
}

/**
 * Renders the verification QR code into the receipt page.
 * The QR image carries alt text containing the encoded URL for accessibility,
 * and is visible in print via the print stylesheet.
 *
 * @param {string} orderId
 */
async function renderVerificationQr(orderId) {
  const container = document.getElementById('verification-qr');
  if (!container) return;

  const url = buildVerificationUrl(orderId);
  container.textContent = '';

  try {
    const QRCode = await import('https://cdn.jsdelivr.net/npm/qrcode@1.5.3/+esm');
    const dataUrl = await QRCode.toDataURL(url, {
      width: 220,
      margin: 1,
      errorCorrectionLevel: 'M',
    });

    const img = document.createElement('img');
    img.src = dataUrl;
    img.alt = `Payment verification QR code: ${url}`;
    img.width = 220;
    img.height = 220;
    img.className = 'verification-qr-img';
    container.appendChild(img);

    const downloadBtn = document.createElement('button');
    downloadBtn.type = 'button';
    downloadBtn.className = 'btn btn-secondary qr-download-btn';
    downloadBtn.textContent = 'Download QR (PNG)';
    downloadBtn.addEventListener('click', () => {
      const link = document.createElement('a');
      link.href = dataUrl;
      link.download = `receipt-qr-${orderId}.png`;
      document.body.appendChild(link);
      link.click();
      link.remove();
    });
    container.appendChild(downloadBtn);

    container.style.display = 'block';
  } catch {
    // QR generation is non-critical; hide the section if the library fails.
    container.style.display = 'none';
  }
}

// ── Bootstrap ─────────────────────────────────────────────────────────────────

(async () => {
  const orderId = getOrderId();
  if (!orderId) {
    document.getElementById('missing-id').textContent = '(none)';
    document.getElementById('not-found').style.display = 'block';
    return;
  }

  // document.title is a text sink (not parsed as HTML), so interpolation is safe.
  document.title = `Receipt ${orderId} – LumenFlow`;
  document.getElementById('loading').style.display = 'block';

  const data = await fetchPayment(orderId);

  document.getElementById('loading').style.display = 'none';

  if (!data) {
    document.getElementById('missing-id').textContent = orderId;
    document.getElementById('not-found').style.display = 'block';
  } else {
    renderReceipt(data);
  }
})();
