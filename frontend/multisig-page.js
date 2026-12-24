  import { CONTRACT_ID, RPC_URL, renderModeBanner, copyButtonHtml, initCopyButtons, formatAmount, formatDate } from './lumenflow-shared.js';
  import { validateOrderId, validateAmount, validateAddress, isValidStellarKey } from './validation.js';

  // ── State ──────────────────────────────────────────────────────────────────

  let state = null; // { paymentId, merchantAddress, tokenAddress, amount, signers, required, signatures: Set }

  // ── Signer management ──────────────────────────────────────────────────────

  function addSigner() {
    const list = document.getElementById('signers-list');
    const index = list.querySelectorAll('.signer-row').length + 1;
    const row = document.createElement('div');
    row.className = 'signer-row';
    row.innerHTML = `
      <input type="text" placeholder="G… signer address" class="signer-input" aria-label="Signer address ${index}" oninput="onSignerInput()" />
      <button type="button" class="btn-icon" onclick="removeSigner(this)" aria-label="Remove signer ${index}">✕</button>`;
    list.appendChild(row);
    updateThresholdLabel();
    // Move focus to the new input for keyboard users
    row.querySelector('.signer-input').focus();
  }

  function removeSigner(btn) {
    const list = document.getElementById('signers-list');
    const rows = list.querySelectorAll('.signer-row');
    if (rows.length <= 1) return; // keep at least one

    const row = btn.closest('.signer-row');
    const rowIndex = Array.from(rows).indexOf(row);

    row.remove();
    updateThresholdLabel();

    // Move focus: try previous row's input, otherwise the "Add signer" button
    const remaining = list.querySelectorAll('.signer-row');
    const focusTarget = remaining[rowIndex - 1]
      ? remaining[rowIndex - 1].querySelector('.signer-input')
      : remaining[0]
        ? remaining[0].querySelector('.signer-input')
        : document.getElementById('add-signer-btn');
    if (focusTarget) focusTarget.focus();
  }

  function getSignerValues() {
    return Array.from(document.querySelectorAll('.signer-input'))
      .map(i => i.value.trim())
      .filter(Boolean);
  }

  function updateThresholdLabel() {
    const count = document.querySelectorAll('.signer-input').length;
    document.getElementById('signer-count').textContent = count;
    validateThreshold();
    updateSubmitState();
  }

  function validateThreshold() {
    const required = parseInt(document.getElementById('required-sigs').value, 10);
    const count    = document.querySelectorAll('.signer-input').length;
    const msg      = document.getElementById('threshold-msg');

    if (!required || required < 1) {
      msg.textContent = 'Required signatures must be at least 1.';
      msg.className   = 'validation-msg bad';
      return false;
    }
    if (required > count) {
      msg.textContent = `Required (${required}) cannot exceed signer count (${count}).`;
      msg.className   = 'validation-msg bad';
      return false;
    }
    msg.textContent = `✔ Valid: ${required} of ${count} signatures required.`;
    msg.className   = 'validation-msg ok';
    return true;
  }

  // ── Form validation ────────────────────────────────────────────────────────
  // Field-level rules live in the shared validation.js module.

  function setErr(id, message) {
    const el = document.getElementById(id);
    if (message) el.textContent = message;
    el.style.display = message ? 'block' : 'none';
    el.classList.toggle('visible', !!message);
  }

  function markInput(id, invalid) {
    const el = document.getElementById(id);
    if (!el) return;
    el.classList.toggle('error', invalid);
    if (invalid) {
      el.setAttribute('aria-invalid', 'true');
    } else {
      el.removeAttribute('aria-invalid');
    }
  }

  const FIELD_ERR_IDS = {
    'payment-id':       'err-payment-id',
    'merchant-address': 'err-merchant',
    'token-address':    'err-token',
    'amount':           'err-amount',
  };

  const FIELD_VALIDATORS = {
    'payment-id':       v => validateOrderId(v, 'Payment ID'),
    'merchant-address': v => validateAddress(v, { label: 'Merchant address' }),
    'token-address':    v => validateAddress(v, { label: 'Token address', prefixes: ['C', 'G'] }),
    'amount':           v => validateAmount(v, { integer: true }),
  };

  function validateField(fieldId, show) {
    const message = FIELD_VALIDATORS[fieldId](document.getElementById(fieldId).value);
    if (show) {
      setErr(FIELD_ERR_IDS[fieldId], message);
      markInput(fieldId, !!message);
    }
    return !message;
  }

  function validateSigners(show) {
    const signerInputs = Array.from(document.querySelectorAll('.signer-input'));
    const signers = signerInputs.map(i => i.value.trim()).filter(Boolean);
    let signerErr = '';
    if (signers.length === 0) {
      signerErr = 'At least one signer is required.';
    } else {
      let anyInvalid = false;
      signerInputs.forEach(input => {
        const value = input.value.trim();
        const bad = value.length > 0 && !isValidStellarKey(value, ['G']);
        if (bad) anyInvalid = true;
        if (!show) return;
        input.classList.toggle('error', bad);
        if (bad) {
          input.setAttribute('aria-invalid', 'true');
        } else {
          input.removeAttribute('aria-invalid');
        }
      });
      if (anyInvalid) signerErr = 'Each signer must be a valid Stellar address (starts with G, 56 characters).';
      else if (new Set(signers).size !== signers.length) signerErr = 'Signer addresses must be unique.';
    }
    if (show) setErr('err-signers', signerErr);
    return !signerErr;
  }

  // show=false checks validity without touching inline errors, so the submit
  // button can be gated without flagging fields the user has not reached yet.
  function validateForm(show = true) {
    let ok = true;
    Object.keys(FIELD_VALIDATORS).forEach(fieldId => {
      if (!validateField(fieldId, show)) ok = false;
    });
    if (!validateSigners(show)) ok = false;
    if (!validateThreshold()) ok = false;
    return ok;
  }

  function updateSubmitState() {
    document.getElementById('submit-btn').disabled = !validateForm(false);
  }

  function onSignerInput() {
    updateThresholdLabel();
    validateSigners(true);
  }

  // ── Contract interaction ───────────────────────────────────────────────────
  // CONTRACT_ID and RPC_URL are imported from lumenflow-shared.js

  /**
   * Wallet adapter hook.
   *
   * Replace the body of `walletAdapter` with your preferred wallet library:
   *   - Freighter:  https://docs.freighter.app
   *   - Albedo:     https://albedo.link/docs
   *   - WalletConnect / Stellar WalletKit (community)
   *
   * The adapter must resolve to { publicKey: string } on success or throw on
   * failure. Downstream call helpers (`callInitiateMultisig`, etc.) then pass
   * the public key to the transaction builder and request signature approval.
   *
   * @returns {Promise<{publicKey: string}>}
   */
  const walletAdapter = {
    /**
     * Request wallet connection. Returns the connected public key.
     * Throws a user-friendly message if the wallet is unavailable.
     */
    async connect() {
      // ── Freighter integration point ─────────────────────────────────────
      // import { isConnected, getPublicKey, requestAccess } from '@stellar/freighter-api';
      // const connected = await isConnected();
      // if (!connected.isConnected) await requestAccess();
      // const result = await getPublicKey();
      // if (result.error) throw new Error(result.error);
      // return { publicKey: result.address };
      // ────────────────────────────────────────────────────────────────────

      throw new Error(
        'No wallet detected. Install the Freighter browser extension (freighter.app) ' +
        'and reload the page, or set window.LUMENFLOW_CONTRACT_ID in demo mode.'
      );
    },

    /**
     * Sign and submit a transaction XDR.
     * @param {string} xdr - Base64-encoded transaction envelope XDR.
     * @returns {Promise<{hash: string}>}
     */
    async signAndSubmit(xdr) {
      // ── Freighter integration point ─────────────────────────────────────
      // import { signTransaction } from '@stellar/freighter-api';
      // const { signedTxXdr, error } = await signTransaction(xdr, { networkPassphrase: Networks.TESTNET });
      // if (error) throw new Error(error);
      // const server = new SorobanRpc.Server(RPC_URL);
      // const tx = TransactionBuilder.fromXDR(signedTxXdr, Networks.TESTNET);
      // const result = await server.sendTransaction(tx);
      // if (result.status === 'ERROR') throw new Error(result.errorResult?.result().switch().name);
      // return { hash: result.hash };
      // ────────────────────────────────────────────────────────────────────

      throw new Error('Wallet adapter not configured. See walletAdapter.signAndSubmit in multisig.html.');
    },
  };

  // Connected wallet public key (null in demo mode or before wallet connect).
  let connectedPublicKey = null;

  async function connectWallet() {
    const btn  = document.getElementById('connect-wallet-btn');
    const bar  = document.getElementById('wallet-bar');
    const text = document.getElementById('wallet-bar-text');
    btn.disabled = true;
    btn.textContent = 'Connecting…';

    if (!CONTRACT_ID) {
      bar.className = 'demo';
      text.textContent = '⚠ Demo mode – set LUMENFLOW_CONTRACT_ID to connect to a live contract.';
      btn.disabled = false;
      btn.textContent = 'Connect Wallet';
      return;
    }

    try {
      const { publicKey } = await walletAdapter.connect();
      connectedPublicKey = publicKey;
      bar.className = 'live';
      text.textContent = `✔ Wallet connected: ${publicKey.slice(0, 8)}…${publicKey.slice(-4)}`;
      btn.textContent = 'Disconnect';
      btn.onclick = disconnectWallet;
      loadPendingPayments({ append: false });
    } catch (e) {
      bar.className = 'error';
      text.textContent = `✖ ${e.message}`;
      btn.disabled = false;
      btn.textContent = 'Retry';
    }
  }

  function disconnectWallet() {
    connectedPublicKey = null;
    _pendingItems = [];
    _pendingCursor = null;
    renderPendingList();
    const bar  = document.getElementById('wallet-bar');
    const text = document.getElementById('wallet-bar-text');
    const btn  = document.getElementById('connect-wallet-btn');
    bar.className = 'demo';
    text.textContent = '⚠ Demo mode – transactions are simulated. Connect a wallet to go live.';
    btn.textContent = 'Connect Wallet';
    btn.onclick = connectWallet;
  }

  async function callInitiateMultisig({ paymentId, merchantAddress, tokenAddress, amount, signers, required }) {
    if (!CONTRACT_ID) {
      // ⚠ DEMO MODE: The logic below is a placeholder. No real transaction is sent.
      // In production, use a Stellar wallet (e.g. Freighter) to sign transactions.
      // NEVER hardcode or expose private keys in frontend code.
      // See docs/multisig-guide.md for production integration instructions.
      await new Promise(r => setTimeout(r, 600));
      return { success: true };
    }
    if (!connectedPublicKey) {
      return { success: false, error: 'Please connect a wallet before initiating a payment.' };
    }
    try {
      const { SorobanRpc, Contract, nativeToScVal, Networks, TransactionBuilder, BASE_FEE } =
        await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');
      const server   = new SorobanRpc.Server(RPC_URL);
      const contract = new Contract(CONTRACT_ID);
      const account  = await server.getAccount(connectedPublicKey);
      const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: Networks.TESTNET })
        .addOperation(contract.call(
          'initiate_multisig_payment',
          nativeToScVal(connectedPublicKey, { type: 'address' }),
          nativeToScVal(paymentId,          { type: 'string'  }),
          nativeToScVal(merchantAddress,    { type: 'address' }),
          nativeToScVal(tokenAddress,       { type: 'address' }),
          nativeToScVal(BigInt(amount),     { type: 'i128'    }),
          nativeToScVal(signers.map(s => nativeToScVal(s, { type: 'address' }))),
          nativeToScVal(required,           { type: 'u32'     }),
        ))
        .setTimeout(30)
        .build();
      const sim = await server.simulateTransaction(tx);
      if (SorobanRpc.Api.isSimulationError(sim)) throw new Error(sim.error);
      const preparedXdr = SorobanRpc.assembleTransaction(tx, sim).build().toXDR();
      await walletAdapter.signAndSubmit(preparedXdr);
      return { success: true };
    } catch (e) {
      return { success: false, error: e.message };
    }
  }

  async function callSignMultisig(paymentId, signerAddress) {
    if (!CONTRACT_ID) {
      // ⚠ DEMO MODE: The signing logic below is a placeholder. No real signature is produced.
      // In production, use a Stellar wallet (e.g. Freighter) to sign transactions.
      // NEVER hardcode or expose private keys in frontend code.
      // See docs/multisig-guide.md for production integration instructions.
      await new Promise(r => setTimeout(r, 400));
      return { success: true };
    }
    if (!connectedPublicKey) {
      return { success: false, error: 'Please connect a wallet to sign.' };
    }
    try {
      const { SorobanRpc, Contract, nativeToScVal, Networks, TransactionBuilder, BASE_FEE } =
        await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');
      const server   = new SorobanRpc.Server(RPC_URL);
      const contract = new Contract(CONTRACT_ID);
      const account  = await server.getAccount(connectedPublicKey);
      const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: Networks.TESTNET })
        .addOperation(contract.call(
          'sign_multisig_payment',
          nativeToScVal(signerAddress, { type: 'address' }),
          nativeToScVal(paymentId,     { type: 'string'  }),
          // ⚠ DEMO MODE: placeholder zero-bytes signature — replace with real wallet-signed bytes in production.
          // In production, the wallet (e.g. Freighter) supplies the real ed25519 signature via signAndSubmit.
          // NEVER derive or pass a real private key here.
          nativeToScVal(new Uint8Array(64)), // placeholder: real signature from wallet
        ))
        .setTimeout(30)
        .build();
      const sim = await server.simulateTransaction(tx);
      if (SorobanRpc.Api.isSimulationError(sim)) throw new Error(sim.error);
      const preparedXdr = SorobanRpc.assembleTransaction(tx, sim).build().toXDR();
      await walletAdapter.signAndSubmit(preparedXdr);
      return { success: true };
    } catch (e) {
      return { success: false, error: e.message };
    }
  }

  async function callExecuteMultisig(paymentId) {
    if (!CONTRACT_ID) {
      // ⚠ DEMO MODE: The execution logic below is a placeholder. No real transaction is sent.
      // In production, use a Stellar wallet (e.g. Freighter) to sign transactions.
      // NEVER hardcode or expose private keys in frontend code.
      // See docs/multisig-guide.md for production integration instructions.
      await new Promise(r => setTimeout(r, 500));
      return { success: true };
    }
    if (!connectedPublicKey) {
      return { success: false, error: 'Please connect a wallet to execute.' };
    }
    try {
      const { SorobanRpc, Contract, nativeToScVal, Networks, TransactionBuilder, BASE_FEE } =
        await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');
      const server   = new SorobanRpc.Server(RPC_URL);
      const contract = new Contract(CONTRACT_ID);
      const account  = await server.getAccount(connectedPublicKey);
      const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: Networks.TESTNET })
        .addOperation(contract.call(
          'execute_multisig_payment',
          nativeToScVal(connectedPublicKey, { type: 'address' }),
          nativeToScVal(paymentId,          { type: 'string'  }),
        ))
        .setTimeout(30)
        .build();
      const sim = await server.simulateTransaction(tx);
      if (SorobanRpc.Api.isSimulationError(sim)) throw new Error(sim.error);
      const preparedXdr = SorobanRpc.assembleTransaction(tx, sim).build().toXDR();
      await walletAdapter.signAndSubmit(preparedXdr);
      return { success: true };
    } catch (e) {
      return { success: false, error: e.message };
    }
  }

  // ── Pending approvals (get_pending_multisig_payments) ──────────────────────
  // Lists every MultisigPayment where the connected signer is a required
  // signer and has not signed yet. Supports cursor-based "load more".

  const PENDING_PAGE_SIZE = 10;
  let _pendingCursor = null;
  let _pendingItems  = [];
  let _pendingLoading = false;

  /**
   * Query the contract for payments awaiting the given signer's approval.
   *
   * @param {string} signer
   * @param {{cursor?: string|null, limit?: number}} [opts]
   * @returns {Promise<{success: boolean, data?: {items: object[], next_cursor: string|null}, error?: string}>}
   */
  async function callGetPendingMultisigPayments(signer, { cursor = null, limit = PENDING_PAGE_SIZE } = {}) {
    if (!CONTRACT_ID) {
      // Demo mode: derive pending items from the local in-memory state.
      const items = state && state.signers.includes(signer) && !state.signatures.has(signer)
        ? [{
            payment_id: state.paymentId,
            amount: state.amount,
            token_address: state.tokenAddress,
            merchant_address: state.merchantAddress,
            signers: state.signers,
            required_signatures: state.required,
            collected: Array.from(state.signatures),
          }]
        : [];
      return { success: true, data: { items, next_cursor: null } };
    }
    if (!connectedPublicKey) {
      return { success: false, error: 'Wallet not connected.' };
    }
    try {
      const { SorobanRpc, Contract, nativeToScVal, Networks, TransactionBuilder, BASE_FEE, scValToNative } =
        await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');
      const server   = new SorobanRpc.Server(RPC_URL);
      const contract = new Contract(CONTRACT_ID);
      const account  = await server.getAccount(connectedPublicKey);
      const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: Networks.TESTNET })
        .addOperation(contract.call(
          'get_pending_multisig_payments',
          nativeToScVal(signer, { type: 'address' }),
          nativeToScVal(cursor ?? '', { type: 'string' }),
          nativeToScVal(limit, { type: 'u32' }),
        ))
        .setTimeout(30)
        .build();
      const sim = await server.simulateTransaction(tx);
      if (SorobanRpc.Api.isSimulationError(sim)) throw new Error(sim.error);
      const raw = scValToNative(sim.result?.retval) || {};
      const items = Array.isArray(raw) ? raw : (raw.items || raw.payments || []);
      const nextCursor = raw.next_cursor ?? raw.cursor ?? null;
      return { success: true, data: { items, next_cursor: nextCursor || null } };
    } catch (e) {
      return { success: false, error: e.message };
    }
  }

  function renderPendingList() {
    const list = document.getElementById('pending-list');
    const empty = document.getElementById('pending-empty');
    const moreBtn = document.getElementById('pending-load-more');
    if (!list) return;

    list.innerHTML = '';
    if (empty) empty.style.display = _pendingItems.length ? 'none' : 'block';

    _pendingItems.forEach(item => {
      const paymentId = item.payment_id ?? item.paymentId ?? '';
      const amount    = item.amount ?? '';
      const signers   = item.signers ?? [];
      const signed    = Array.isArray(item.collected) ? item.collected.length : (item.signed_count ?? 0);
      const required  = item.required_signatures ?? item.required ?? 0;

      const li = document.createElement('li');
      li.className = 'pending-item';
      li.innerHTML = `
        <div class="pending-item-head">
          <code>${paymentId}</code>
          <span class="pending-amount">${formatAmount(amount)}</span>
        </div>
        <div class="pending-item-meta">
          <span>${signed} / ${required} signed</span>
          <span>${signers.length} signer(s)</span>
        </div>
        <button type="button" class="btn-secondary pending-sign-btn" data-payment-id="${paymentId}">
          Sign
        </button>`;
      li.querySelector('.pending-sign-btn').addEventListener('click', () => signPendingPayment(paymentId));
      list.appendChild(li);
    });

    if (moreBtn) {
      moreBtn.style.display = _pendingCursor ? 'inline-block' : 'none';
    }
  }

  async function loadPendingPayments({ append = false } = {}) {
    if (_pendingLoading) return;
    if (!connectedPublicKey) {
      _pendingItems = [];
      _pendingCursor = null;
      renderPendingList();
      return;
    }
    _pendingLoading = true;
    const moreBtn = document.getElementById('pending-load-more');
    if (moreBtn) { moreBtn.disabled = true; moreBtn.textContent = 'Loading…'; }

    const cursor = append ? _pendingCursor : null;
    const result = await callGetPendingMultisigPayments(connectedPublicKey, { cursor });

    if (result.success) {
      const { items, next_cursor } = result.data;
      _pendingItems = append ? _pendingItems.concat(items) : items;
      _pendingCursor = next_cursor || null;
    } else {
      const alertEl = document.getElementById('pending-alert');
      if (alertEl) {
        alertEl.textContent = result.error || 'Failed to load pending approvals.';
        alertEl.className = 'alert alert-error';
        alertEl.style.display = 'block';
      }
    }

    _pendingLoading = false;
    if (moreBtn) { moreBtn.disabled = false; moreBtn.textContent = 'Load more'; }
    renderPendingList();
  }

  async function signPendingPayment(paymentId) {
    if (!connectedPublicKey) return;
    const result = await callSignMultisig(paymentId, connectedPublicKey);
    if (result.success) {
      // Refresh the pending list after signing so the item disappears.
      await loadPendingPayments({ append: false });
    } else {
      const alertEl = document.getElementById('pending-alert');
      if (alertEl) {
        alertEl.textContent = result.error || 'Signing failed.';
        alertEl.className = 'alert alert-error';
        alertEl.style.display = 'block';
      }
    }
  }

  // ── Polling ────────────────────────────────────────────────────────────────
  // Polls get_multisig_payment every 10 seconds while the payment is pending.
  // Stops automatically when the signature threshold is met, the payment is
  // executed/cancelled, or expires.

  /** @type {ReturnType<typeof setInterval>|null} */
  let _pollInterval = null;

  /**
   * Query the contract for the current multisig payment state.
   * In demo mode returns the local in-memory state so the UI stays functional
   * without a live contract.
   *
   * @param {string} paymentId
   * @returns {Promise<{success: boolean, data?: object, error?: string}>}
   */
  async function callGetMultisigPayment(paymentId) {
    if (!CONTRACT_ID) {
      // Demo mode: mirror local state so tests / previews work without a contract.
      return { success: true, data: state };
    }
    if (!connectedPublicKey) {
      return { success: false, error: 'Wallet not connected.' };
    }
    try {
      const { SorobanRpc, Contract, nativeToScVal, Networks, TransactionBuilder, BASE_FEE, scValToNative } =
        await import('https://cdn.jsdelivr.net/npm/@stellar/stellar-sdk@12/+esm');
      const server   = new SorobanRpc.Server(RPC_URL);
      const contract = new Contract(CONTRACT_ID);
      const account  = await server.getAccount(connectedPublicKey);
      const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: Networks.TESTNET })
        .addOperation(contract.call(
          'get_multisig_payment',
          nativeToScVal(connectedPublicKey, { type: 'address' }),
          nativeToScVal(paymentId,          { type: 'string'  }),
        ))
        .setTimeout(30)
        .build();
      const sim = await server.simulateTransaction(tx);
      if (SorobanRpc.Api.isSimulationError(sim)) throw new Error(sim.error);
      const result = scValToNative(sim.result?.retval);
      return { success: true, data: result };
    } catch (e) {
      return { success: false, error: e.message };
    }
  }

  /**
   * Start polling get_multisig_payment every 10 seconds.
   * Polling stops when:
   *   – collected signatures >= required_signatures (threshold met)
   *   – payment is marked executed or cancelled
   *   – payment expires (expires_at in the past)
   */
  function startPolling() {
    stopPolling(); // clear any previous interval
    _pollInterval = setInterval(async () => {
      if (!state) { stopPolling(); return; }

      const result = await callGetMultisigPayment(state.paymentId);
      if (!result.success) return; // transient error — keep polling

      const ms = result.data;

      // Sync signatures into local state from the contract response
      if (ms && ms.collected && Array.isArray(ms.collected)) {
        ms.collected.forEach(entry => {
          const addr = entry.signer ?? entry;
          if (addr) state.signatures.add(addr);
        });
      }

      renderProgress();

      // Determine stopping conditions
      const thresholdMet  = state.signatures.size >= state.required;
      const isExecuted    = ms && ms.executed;
      const isCancelled   = ms && ms.cancelled;
      const isExpired     = ms && ms.expires_at && (Date.now() / 1000) > ms.expires_at;

      if (thresholdMet || isExecuted || isCancelled || isExpired) {
        stopPolling();
      }
    }, 10_000); // poll every 10 seconds
  }

  function stopPolling() {
    if (_pollInterval !== null) {
      clearInterval(_pollInterval);
      _pollInterval = null;
    }
  }

  // ── Confirmation modal focus management ────────────────────────────────────

  /** @type {{deactivate: () => void}|null} */
  let _modalFocusHandle = null;
  /** @type {HTMLElement|null} */
  let _modalTriggerEl = null;
  /** @type {(() => void)|null} */
  let _pendingSubmit = null;
  let _submitting = false;

  function getConfirmModalEl() {
    return document.getElementById('confirm-modal');
  }

  /**
   * Open the confirmation modal and trap focus inside it.
   * Escape closes the modal and returns focus to the trigger element.
   */
  function showConfirmModal(details) {
    const dialog = getConfirmModalEl();
    if (!dialog) return;

    // Remember the element that opened the modal so focus can be restored.
    _modalTriggerEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;

    // Populate the summary if the markup provides a slot for it.
    const summary = document.getElementById('confirm-summary');
    if (summary && details) {
      summary.textContent =
        `Send ${details.amount} of ${details.tokenAddress} to ${details.merchantAddress} ` +
        `(${details.required} of ${details.signers.length} signatures required).`;
    }

    dialog.setAttribute('aria-modal', 'true');
    dialog.setAttribute('role', 'dialog');
    dialog.hidden = false;
    dialog.style.display = 'block';

    // Release any previous trap before installing a new one.
    if (_modalFocusHandle) {
      _modalFocusHandle.deactivate();
      _modalFocusHandle = null;
    }

    const LumenFocus = window.LumenFocus;
    if (LumenFocus && typeof LumenFocus.trapModal === 'function') {
      _modalFocusHandle = LumenFocus.trapModal(dialog, { onEscape: closeConfirmModal });
    } else {
      // Fallback: at minimum handle Escape so the modal can always be dismissed.
      dialog.addEventListener('keydown', _fallbackEscapeHandler);
    }
  }

  function _fallbackEscapeHandler(event) {
    if (event.key === 'Escape') {
      event.preventDefault();
      closeConfirmModal();
    }
  }

  /**
   * Close the confirmation modal, release the focus trap exactly once and
   * return focus to the element that opened the modal.
   */
  function closeConfirmModal() {
    const dialog = getConfirmModalEl();
    if (!dialog) return;

    if (_modalFocusHandle) {
      _modalFocusHandle.deactivate();
      _modalFocusHandle = null;
    } else {
      dialog.removeEventListener('keydown', _fallbackEscapeHandler);
    }

    dialog.hidden = true;
    dialog.style.display = 'none';
    dialog.removeAttribute('aria-modal');

    const trigger = _modalTriggerEl;
    _modalTriggerEl = null;
    if (trigger && typeof trigger.focus === 'function' && document.contains(trigger)) {
      trigger.focus();
    }
  }

  /** User confirmed the modal: close it, then run the deferred submit. */
  function confirmModalSubmit() {
    const pending = _pendingSubmit;
    _pendingSubmit = null;
    closeConfirmModal();
    if (pending) pending();
  }

  // ── Submit ─────────────────────────────────────────────────────────────────

  async function submitForm() {
    if (!validateForm()) return;

    const paymentId       = document.getElementById('payment-id').value.trim();
    const merchantAddress = document.getElementById('merchant-address').value.trim();
    const tokenAddress    = document.getElementById('token-address').value.trim();
    const amount          = Number(document.getElementById('amount').value.trim());
    const signers         = getSignerValues();
    const required        = parseInt(document.getElementById('required-sigs').value, 10);

    // Show the confirmation modal.  The actual RPC call is deferred until the
    // user clicks "Confirm & Submit".
    _pendingSubmit = () => _doSubmit({ paymentId, merchantAddress, tokenAddress, amount, signers, required });
    showConfirmModal({ merchantAddress, amount, tokenAddress, signers, required });
  }

  /**
   * Perform the actual multisig initiation after modal confirmation.
   */
  async function _doSubmit({ paymentId, merchantAddress, tokenAddress, amount, signers, required }) {
    // Idempotency guard: reject any concurrent submission attempt.
    if (_submitting) return;
    _submitting = true;

    const btn = document.getElementById('submit-btn');
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    btn.textContent = 'Initiating…';

    // Clear any previous alert
    const alertEl = document.getElementById('form-alert');
    alertEl.style.display = 'none';

    const result = await callInitiateMultisig({ paymentId, merchantAddress, tokenAddress, amount, signers, required });

    if (!result.success) {
      const alert = document.getElementById('form-alert');
      alert.textContent = result.error || 'Failed to initiate payment.';
      alert.className   = 'alert alert-error';
      alert.style.display = 'block';
      btn.disabled = false;
      btn.removeAttribute('aria-busy');
      btn.textContent = 'Initiate Payment';
      _submitting = false;
      return;
    }

    // Store state and show progress panel.
    state = { paymentId, merchantAddress, tokenAddress, amount, signers, required, signatures: new Set() };
    document.getElementById('form-panel').style.display = 'none';
    renderProgress();
    document.getElementById('progress-panel').style.display = 'block';

    // Begin live polling for signature updates (issue #1355)
    startPolling();
  }

  // ── Progress ───────────────────────────────────────────────────────────────

  function renderProgress() {
    const { paymentId, signers, required, signatures } = state;
    const signed = signatures.size;
    const pct    = Math.round((signed / signers.length) * 100);

    // Show Payment ID with copy button
    let idDisplay = document.getElementById('progress-payment-id');
    if (!idDisplay) {
      idDisplay = document.createElement('p');
      idDisplay.id = 'progress-payment-id';
      idDisplay.style.cssText = 'font-size:0.82rem;color:#555;margin-bottom:0.75rem;';
      document.getElementById('progress-panel').querySelector('.progress-header').after(idDisplay);
    }
    idDisplay.innerHTML = `Payment ID: <code>${paymentId}</code>${copyButtonHtml(paymentId, 'Copy payment ID')}`;

    document.getElementById('progress-bar').style.width = pct + '%';
    document.getElementById('progress-bar').setAttribute('aria-valuenow', String(pct));
    document.getElementById('progress-fraction').textContent = `${signed} / ${signers.length} signed`;
    document.getElementById('progress-label').textContent =
      signed >= required
        ? `✔ Threshold met (${required} required). Ready to execute.`
        : `${required - signed} more signature(s) needed to reach threshold.`;

    const list = document.getElementById('signer-status-list');
    list.innerHTML = '';
    signers.forEach(addr => {
      const isSigned = signatures.has(addr);
      const li = document.createElement('li');
      li.innerHTML = `
        <span class="sig-icon">${isSigned ? '✅' : '⬜'}</span>
        <span class="sig-addr"><code title="${addr}">${addr.slice(0,8)}…</code>${copyButtonHtml(addr, 'Copy signer address')}</span>
        <span class="sig-status ${isSigned ? 'signed' : 'pending'}">${isSigned ? 'Signed' : 'Pending'}</span>
        <button class="sign-btn" onclick="signPayment('${addr}')" ${isSigned ? 'disabled' : ''}>
          ${isSigned ? 'Signed' : 'Sign'}
        </button>`;
      list.appendChild(li);
    });

    const execBtn = document.getElementById('execute-btn');
    const thresholdMet = signed >= required;
    execBtn.disabled = !thresholdMet;
    execBtn.setAttribute('aria-disabled', String(!thresholdMet));
  }

  async function signPayment(signerAddress) {
    const btn = [...document.querySelectorAll('.sign-btn')]
      .find(b => b.onclick && b.onclick.toString().includes(signerAddress));
    if (btn) { btn.disabled = true; btn.textContent = 'Signing…'; }

    const result = await callSignMultisig(state.paymentId, signerAddress);

    if (result.success) {
      state.signatures.add(signerAddress);
      renderProgress();
    } else {
      if (btn) { btn.disabled = false; btn.textContent = 'Sign'; }
      showExecuteAlert(result.error || 'Signing failed.', false);
    }
  }

  async function executePayment() {
    const btn = document.getElementById('execute-btn');
    btn.disabled = true;
    btn.textContent = 'Executing…';

    const result = await callExecuteMultisig(state.paymentId);

    if (result.success) {
      stopPolling(); // threshold met and executed — no more polling needed
      showExecuteAlert('✔ Payment executed successfully!', true);
      btn.textContent = 'Executed';
    } else {
      btn.disabled = false;
      btn.textContent = 'Execute Payment';
      showExecuteAlert(result.error || 'Execution failed.', false);
    }
  }

  function showExecuteAlert(msg, success) {
    const el = document.getElementById('execute-alert');
    el.textContent   = msg;
    el.className     = 'alert ' + (success ? 'alert-success' : 'alert-error');
    el.style.display = 'block';
  }

  // ── Init ───────────────────────────────────────────────────────────────────

  // Expose handlers used by inline onclick attributes (required for ES modules)
  window.addSigner       = addSigner;
  window.removeSigner    = removeSigner;
  window.updateThresholdLabel = updateThresholdLabel;
  window.validateThreshold    = validateThreshold;
  window.onSignerInput   = onSignerInput;
  window.submitForm      = submitForm;
  window.signPayment     = signPayment;
  window.executePayment  = executePayment;
  window.connectWallet   = connectWallet;
  window.stopPolling     = stopPolling;
  window.showConfirmModal   = showConfirmModal;
  window.closeConfirmModal  = closeConfirmModal;
  window.confirmModalSubmit = confirmModalSubmit;
  window.loadPendingPayments = loadPendingPayments;
  window.signPendingPayment  = signPendingPayment;

  const pendingLoadMoreBtn = document.getElementById('pending-load-more');
  if (pendingLoadMoreBtn) {
    pendingLoadMoreBtn.addEventListener('click', () => loadPendingPayments({ append: true }));
  }

  document.getElementById('required-sigs').addEventListener('input', () => {
    validateThreshold();
    updateSubmitState();
  });

  Object.keys(FIELD_VALIDATORS).forEach(fieldId => {
    document.getElementById(fieldId).addEventListener('input', () => {
      validateField(fieldId, true);
      updateSubmitState();
    });
  });

  // Show the demo security notice banner when no CONTRACT_ID is configured.
  // This makes it explicit to developers that the page is in demo/placeholder mode.
  if (!CONTRACT_ID) {
    const notice = document.getElementById('demo-security-notice');
    if (notice) notice.style.display = 'block';
  }

  renderModeBanner();
  initCopyButtons(document.body);
  updateThresholdLabel();
  renderPendingList();
