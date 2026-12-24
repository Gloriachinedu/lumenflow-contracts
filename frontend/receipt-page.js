  import { CONTRACT_ID, RPC_URL, formatAmount, formatDate, renderModeBanner, formatTokenAmount, convertToXlm, getTokenMetadata, copyButtonHtml, initCopyButtons } from './lumenflow-shared.js';
  import { validateOrderId } from './validation.js';
  import { receiptCache } from './receipt-cache.js';
  import QRCode from 'https://cdn.jsdelivr.net/npm/qrcode@1.5.3/+esm';

  // ── Routing ────────────────────────────────────────────────────────────────
  // Supports both:
  //   /receipt/ORDER_001          (path-based, requires server routing)
  //   /receipt.html?orderId=ORDER_001  (query-param fallback)

  function getOrderId() {
    const path = window.location.pathname;
    const match = path.match(/\/receipt\/([^/?#]+)/);
    if (match) return decodeURIComponent(match[1]);
    const params = new URLSearchParams(window.location.search);
    // Support both `orderId` (legacy) and `order_id` (generated payment links)
    return params.get('orderId') || params.get('order_id');
  }

  function escapeHtml(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  // ── Refund helpers ─────────────────────────────────────────────────────────
  function refundStatusIcon(status) {
    return { Pending: '⏳', Approved: '✔', Rejected: '✗', Completed: '✅' }[status] || '•';
  }

  function refundStatusLabel(status) {
    return { Pending: 'Pending Review', Approved: 'Approved', Rejected: 'Rejected', Completed: 'Refunded' }[status] || status;
  }

  function refundStatusClass(status) {
    return { Pending: 'step-status-pending', Approved: 'step-status-approved', Rejected: 'step-status-rejected', Completed: 'step-status-completed' }[status] || '';
  }

  function buildRefundTimeline(r) {
    const steps = [];

    // Step 1 — always present: submitted
    steps.push(`<div class="timeline-step step-status-approved">
      <em class="refund-status-icon">📩</em> Submitted — ${formatDate(r.created_at)}
    </div>`);

    // Step 2 — middle state
    if (r.status === 'Completed' || r.status === 'Approved') {
      steps.push(`<div class="timeline-step step-status-approved">
        <em class="refund-status-icon">✔</em> Approved
      </div>`);
    } else if (r.status === 'Rejected') {
      steps.push(`<div class="timeline-step step-status-rejected">
        <em class="refund-status-icon">✗</em> Rejected
      </div>`);
    } else {
      steps.push(`<div class="timeline-step step-status-pending">
        <em class="refund-status-icon">⏳</em> Awaiting merchant review
      </div>`);
    }

    // Step 3 — completed transfer
    if (r.status === 'Completed' && r.executed_at) {
      steps.push(`<div class="timeline-step step-status-completed">
        <em class="refund-status-icon">✅</em> Refund transferred — ${formatDate(r.executed_at)}
      </div>`);
    }

    return `<div class="refund-timeline">${steps.join('')}</div>`;
  }

  // ── Status badge (local to receipt page) ──────────────────────────────────
  function statusBadge(status) {
    const map = {
      Pending:           { label: '⏳ Pending',           cls: 'badge-pending'   },
      Completed:         { label: '✔ Completed',          cls: 'badge-completed' },
      Failed:            { label: '✗ Failed',             cls: 'badge-failed'    },
      PartiallyRefunded: { label: '↩ Partially Refunded', cls: 'badge-partial'   },
      FullyRefunded:     { label: '↩ Fully Refunded',     cls: 'badge-refunded'  },
    };
    return map[status] || { label: status || 'Unknown', cls: 'badge-unknown' };
  }

  // ── Live status polling ────────────────────────────────────────────────────
  const POLL_INTERVAL_MS = 5000;
  const TERMINAL_STATUSES = new Set(['Completed', 'Failed']);

  const pollState = {
    orderId: null,
    status: null,
    timerId: null,
    active: false,
    visibilityHandler: null,
  };

  function announceStatus(status) {
    const announcer = document.getElementById('status-announcer');
    if (announcer) announcer.textContent = `Payment status updated to ${status}`;
  }

  function applyStatusUpdate(status) {
    const { label, cls } = statusBadge(status);
    const badge = document.getElementById('status-badge');
    if (badge) {
      badge.textContent = label;
      badge.className = 'badge ' + cls;
    }
    announceStatus(status);
  }

  function stopPolling() {
    if (pollState.timerId !== null) {
      clearTimeout(pollState.timerId);
      pollState.timerId = null;
    }
    pollState.active = false;
  }

  function teardownPolling() {
    stopPolling();
    if (pollState.visibilityHandler) {
      document.removeEventListener('visibilitychange', pollState.visibilityHandler);
      pollState.visibilityHandler = null;
    }
    pollState.orderId = null;
  }

  async function pollOnce() {
    if (!pollState.active || !pollState.orderId) return;
    if (document.hidden) return;

    const orderId = pollState.orderId;
    let fresh = null;
    try {
      fresh = await fetchPayment(orderId);
    } catch {
      fresh = null;
    }

    // Bail out if polling was stopped while the request was in flight.
    if (!pollState.active || pollState.orderId !== orderId) return;

    const newStatus = fresh && fresh.payment ? fresh.payment.status : null;
    if (newStatus && newStatus !== pollState.status) {
      pollState.status = newStatus;
      applyStatusUpdate(newStatus);
    }

    if (newStatus && TERMINAL_STATUSES.has(newStatus)) {
      stopPolling();
      return;
    }

    if (pollState.active && !document.hidden) {
      pollState.timerId = setTimeout(pollOnce, POLL_INTERVAL_MS);
    }
  }

  function startPolling(orderId) {
    teardownPolling();
    pollState.orderId = orderId;
    pollState.status = 'Pending';
    pollState.active = true;

    pollState.visibilityHandler = () => {
      if (document.hidden) {
        stopPolling();
      } else if (pollState.active && pollState.orderId) {
        stopPolling();
        pollState.active = true;
        pollOnce();
      }
    };
    document.addEventListener('visibilitychange', pollState.visibilityHandler);

    window.addEventListener('pagehide', teardownPolling, { once: true });
    window.addEventListener('unload', teardownPolling, { once: true });

    pollState.timerId = setTimeout(pollOnce, POLL_INTERVAL_MS);
  }

  async function fetchPayment(orderId) {
    // If no contract configured, fall back to demo data so the page is usable
    // in a static preview without a live contract.
    if (!CONTRACT_ID) return getDemoData(orderId);

    const { SorobanRpc, Contract, nativeToScVal, scValToNative, Networks } =
      await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');

    const server   = new SorobanRpc.Server(RPC_URL);
    const contract = new Contract(CONTRACT_ID);

    // get_payment_by_id requires a caller address; use a well-known testnet address
    // for read-only calls (no auth needed for view functions in practice).
    const callerArg = nativeToScVal('GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN', { type: 'address' });
    const idArg     = nativeToScVal(orderId, { type: 'string' });

    try {
      const result = await server.simulateTransaction(
        contract.call('get_payment_by_id', callerArg, idArg)
      );
      if (SorobanRpc.Api.isSimulationError(result)) return null;
      const payment = scValToNative(result.result.retval);

      // Fetch merchant name
      const merchantArg = nativeToScVal(payment.merchant_address, { type: 'address' });
      const mResult = await server.simulateTransaction(
        contract.call('get_merchant', merchantArg)
      );
      const merchant = SorobanRpc.Api.isSimulationError(mResult)
        ? { name: payment.merchant_address, verified: false }
        : scValToNative(mResult.result.retval);

      return { payment, merchant, refunds: [] };
    } catch {
      return null;
    }
  }

  function getDemoData(orderId) {
    if (orderId === 'NOT_FOUND') return null;
    const now = Math.floor(Date.now() / 1000);
    return {
      payment: {
        order_id:         orderId,
        merchant_address: 'GBXGQJWVLWOYHFLVTKWV5FGHA3LNYY2JQKM7OAJAUEQFU6LPCSEFVXON',
        payer:            'GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN',
        token:            'CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC',
        amount:           50000000n,
        status:           'PartiallyRefunded',
        paid_at:          BigInt(now - 7200),
        refunded_amount:  15000000n,
        memo:             'Invoice #001',
      },
      merchant: { name: 'Demo Store', verified: true },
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

  // ── Verification QR code ───────────────────────────────────────────────────

  function buildVerificationUrl(orderId) {
    return `https://lumenflow.app/receipt?order_id=${encodeURIComponent(orderId)}`;
  }

  /**
   * Renders a client-side QR code encoding the verification URL into the
   * receipt's QR container, sets accessible alt text, and wires the PNG
   * download button. Works for both demo and live-contract render paths.
   */
  async function renderVerificationQr(orderId) {
    const container = document.getElementById('qr-code-container');
    if (!container) return;

    const url = buildVerificationUrl(orderId);
    container.innerHTML = '';

    const canvas = document.createElement('canvas');
    canvas.className = 'qr-canvas';
    canvas.setAttribute('role', 'img');
    canvas.setAttribute('aria-label', url);
    container.appendChild(canvas);

    try {
      await QRCode.toCanvas(canvas, url, { width: 200, margin: 1 });
    } catch {
      // Fallback: render as an <img> with alt text so the URL is still exposed.
      const img = document.createElement('img');
      img.className = 'qr-canvas';
      img.alt = url;
      img.src = await QRCode.toDataURL(url, { width: 200, margin: 1 });
      container.innerHTML = '';
      container.appendChild(img);
    }

    const downloadBtn = document.getElementById('qr-download-btn');
    if (downloadBtn) {
      downloadBtn.onclick = () => {
        const source = container.querySelector('canvas') || container.querySelector('img');
        if (!source) return;
        const filename = `lumenflow-receipt-${orderId}.png`;
        const triggerDownload = (href) => {
          const a = document.createElement('a');
          a.href = href;
          a.download = filename;
          document.body.appendChild(a);
          a.click();
          a.remove();
        };

        if (source.tagName === 'CANVAS') {
          if (typeof source.toBlob === 'function') {
            source.toBlob((blob) => {
              if (!blob) return;
              const objectUrl = URL.createObjectURL(blob);
              triggerDownload(objectUrl);
              setTimeout(() => URL.revokeObjectURL(objectUrl), 1000);
            }, 'image/png');
          } else {
            triggerDownload(source.toDataURL('image/png'));
          }
        } else {
          triggerDownload(source.src);
        }
      };
    }
  }

  // ── Render ─────────────────────────────────────────────────────────────────

  function renderReceipt({ payment, merchant, refunds }) {
    renderVerificationQr(payment.order_id);
    const orderIdEl = document.getElementById('field-order-id');
    orderIdEl.innerHTML = `<code>${escapeHtml(payment.order_id)}</code>${copyButtonHtml(payment.order_id, 'Copy order ID')}`;

    const merchantEl = document.getElementById('field-merchant-name');
    merchantEl.innerHTML = `${escapeHtml(merchant.name || payment.merchant_address)}${copyButtonHtml(payment.merchant_address, 'Copy merchant address')}`;

    document.getElementById('field-date').textContent        = formatDate(payment.paid_at);
    document.getElementById('field-token').innerHTML         = `<code>${escapeHtml(payment.token)}</code>${copyButtonHtml(payment.token, 'Copy token address')}`;

    if (merchant.verified) {
      document.getElementById('verified-badge').style.display = 'inline-flex';
    }

    const { label, cls } = statusBadge(payment.status);
    const badge = document.getElementById('status-badge');
    badge.textContent = label;
    badge.className   = 'badge ' + cls;

    // ── Amount display (currency-aware) ───────────────────────────────────────
    const amountEl    = document.getElementById('field-amount');
    const xlmEqEl     = document.getElementById('field-amount-xlm-eq');
    const currencyToggle = document.getElementById('currency-display-select');

    function refreshAmount() {
      const mode = currencyToggle ? currencyToggle.value : 'native';
      if (mode === 'xlm') {
        amountEl.textContent = convertToXlm(payment.amount, payment.token);
      } else {
        amountEl.textContent = formatTokenAmount(payment.amount, payment.token);
      }
      // Show XLM equivalent only when the token isn't already XLM
      const isXlm = !payment.token || payment.token === 'native';
      if (xlmEqEl) {
        xlmEqEl.style.display = (!isXlm && mode === 'native') ? 'block' : 'none';
        xlmEqEl.textContent   = '≈ ' + convertToXlm(payment.amount, payment.token);
      }
    }

    refreshAmount();
    if (currencyToggle) {
      currencyToggle.addEventListener('change', refreshAmount);
    }

    if (refunds && refunds.length > 0) {
      const list = document.getElementById('refunds-list');
      refunds.forEach(r => {
        const needsHelp = r.status === 'Pending' || r.status === 'Rejected';

        const item = document.createElement('div');
        item.className = 'refund-item';

        // Row 1 — status + amount (all untrusted values via textContent)
        const row1 = document.createElement('div');
        row1.className = 'refund-row';

        const statusSpan = document.createElement('span');
        const statusIcon = document.createElement('em');
        statusIcon.className = 'refund-status-icon';
        statusIcon.textContent = refundStatusIcon(r.status);
        const statusStrong = document.createElement('strong');
        statusStrong.textContent = refundStatusLabel(r.status);
        statusSpan.appendChild(statusIcon);
        statusSpan.appendChild(statusStrong);
        if (r.dispute_reason) {
          const disputeBadge = document.createElement('span');
          disputeBadge.className = 'dispute-badge';
          disputeBadge.textContent = '⚠ Disputed';
          statusSpan.appendChild(disputeBadge);
        }

        const amountSpan = document.createElement('span');
        const amountStrong = document.createElement('strong');
        amountStrong.textContent = formatTokenAmount(r.amount, payment.token);
        amountSpan.appendChild(amountStrong);

        row1.appendChild(statusSpan);
        row1.appendChild(amountSpan);

        // Row 2 — reason + date
        const row2 = document.createElement('div');
        row2.className = 'refund-row';
        row2.style.fontSize = '0.8rem';
        row2.style.color = '#666';

        const reasonSpan = document.createElement('span');
        const reasonLabel = document.createElement('strong');
        reasonLabel.textContent = 'Reason:';
        reasonSpan.appendChild(reasonLabel);
        reasonSpan.appendChild(document.createTextNode(' ' + (r.reason || '—')));

        const dateSpan = document.createElement('span');
        dateSpan.textContent = formatDate(r.created_at);

        row2.appendChild(reasonSpan);
        row2.appendChild(dateSpan);

        item.appendChild(row1);
        item.appendChild(row2);

        // Dispute note (reason escaped via textContent)
        if (r.dispute_reason) {
          const disputeSection = document.createElement('div');
          disputeSection.className = 'dispute-section';
          const disputeTitle = document.createElement('strong');
          disputeTitle.textContent = '⚠ Dispute Note';
          disputeSection.appendChild(disputeTitle);
          disputeSection.appendChild(document.createTextNode(' ' + r.dispute_reason));
          item.appendChild(disputeSection);
        }

        // Timeline (built from trusted, formatted dates only)
        const timelineWrap = document.createElement('div');
        timelineWrap.innerHTML = buildRefundTimeline(r);
        item.appendChild(timelineWrap);

        // Help link (static markup)
        if (needsHelp) {
          const helpLink = document.createElement('a');
          helpLink.className = 'help-link';
          helpLink.href = 'mailto:support@lumenflow.io?subject=Refund%20query';
          helpLink.textContent = 'Need help? Contact support →';
          item.appendChild(helpLink);
        }

        list.appendChild(item);
      });
      document.getElementById('refunds-section').style.display = 'block';
    }

    document.getElementById('receipt-content').style.display = 'block';
  }

  function copyLink() {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(window.location.href)
        .then(() => alert('Link copied!'))
        .catch(() => prompt('Copy this link:', window.location.href));
      return;
    }
    prompt('Copy this link:', window.location.href);
  }
  window.copyLink = copyLink;

  // ── Payment link pre-fill ──────────────────────────────────────────────────

  /**
   * Returns the payment-link params from the current URL, or null if this is
   * not a generated payment link (i.e. the `merchant` param is absent).
   */
  function getPaymentLinkParams() {
    const p = new URLSearchParams(window.location.search);
    if (!p.get('merchant')) return null;
    return {
      merchant: p.get('merchant'),
      token:    p.get('token') || '',
      amount:   p.get('amount') || '0',
      orderId:  p.get('order_id') || p.get('orderId') || '',
      memo:     p.get('memo') || '',
      expires:  parseInt(p.get('expires') || '0', 10),
    };
  }

  function renderPaymentLinkPrefill(params) {
    const expired = params.expires && Date.now() > params.expires;

    document.getElementById('prefill-merchant').textContent  = params.merchant;
    document.getElementById('prefill-order-id').textContent  = params.orderId;
    document.getElementById('prefill-amount').textContent    = formatAmount(BigInt(params.amount)) + ' XLM';
    document.getElementById('prefill-token').textContent     = params.token;

    if (params.memo) {
      document.getElementById('prefill-memo').textContent    = params.memo;
      document.getElementById('prefill-memo-row').style.display = 'block';
    }

    if (params.expires) {
      // Use Intl.DateTimeFormat via shared formatDate for locale-aware display (issue #1017)
      // params.expires is a Unix timestamp in seconds
      document.getElementById('prefill-expiry').textContent  =
        formatDate(params.expires);
    } else {
      document.getElementById('prefill-expiry-row').style.display = 'none';
    }

    if (expired) {
      document.getElementById('prefill-expired-badge').style.display = 'inline-flex';
      document.getElementById('prefill-pay-btn').disabled = true;
      document.getElementById('prefill-pay-note').style.display = 'block';
    }

    document.getElementById('payment-prefill').style.display = 'block';
  }

  // ── Bootstrap ──────────────────────────────────────────────────────────────

  (async () => {
    renderModeBanner();
    initCopyButtons(document.body);

    // Check if this URL was generated by the payment link generator.
    // If `merchant` is in the query string, show the pre-fill form instead of
    // trying to look up a receipt that may not exist yet.
    const linkParams = getPaymentLinkParams();
    if (linkParams) {
      renderPaymentLinkPrefill(linkParams);
      return;
    }

    const orderId = getOrderId();
    if (validateOrderId(orderId)) {
      document.getElementById('missing-id').textContent = orderId || '(none)';
      document.getElementById('not-found').style.display = 'block';
      return;
    }

    document.title = `Receipt ${orderId} – LumenFlow`;
    document.getElementById('loading').style.display = 'block';

    // Invalidate cached receipts whenever a refund is processed for this order.
    if (typeof receiptCache.initRefundInvalidation === 'function') {
      receiptCache.initRefundInvalidation();
    } else if (typeof receiptCache.subscribeToRefunds === 'function') {
      receiptCache.subscribeToRefunds();
    }

    const refreshingEl = document.getElementById('refreshing-indicator');
    const showRefreshing = () => { if (refreshingEl) refreshingEl.style.display = 'inline'; };
    const hideRefreshing = () => { if (refreshingEl) refreshingEl.style.display = 'none'; };

    let data;
    try {
      const entry = await receiptCache.getWithRevalidate(
        orderId,
        () => fetchPayment(orderId),
        {
          onRevalidated: (fresh) => {
            hideRefreshing();
            if (fresh) renderReceipt(fresh);
          },
        }
      );

      // Support both a bare value and a { data, stale } cache entry shape.
      if (entry && typeof entry === 'object' && 'data' in entry) {
        data = entry.data;
        if (entry.stale) showRefreshing();
      } else {
        data = entry;
      }
    } catch (err) {
      hideRefreshing();
      data = null;
    }

    document.getElementById('loading').style.display = 'none';

    if (!data) {
      hideRefreshing();
      document.getElementById('missing-id').textContent = orderId;
      document.getElementById('not-found').style.display = 'block';
    } else {
      renderReceipt(data);
      if (data.payment && data.payment.status === 'Pending') {
        startPolling(orderId);
      }
    }
  })();
