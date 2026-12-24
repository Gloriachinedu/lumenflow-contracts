/**
 * Tests for real-time payment status polling on the receipt page.
 * Issue #1650
 */

'use strict';

// ---------------------------------------------------------------------------
// Minimal DOM / environment shims (no external test framework required)
// ---------------------------------------------------------------------------

function createElement(tagName) {
  const el = {
    tagName: String(tagName).toUpperCase(),
    className: '',
    textContent: '',
    attributes: {},
    children: [],
    classList: {
      _set: new Set(),
      add(...names) {
        names.forEach((n) => this._set.add(n));
        el.className = Array.from(this._set).join(' ');
      },
      remove(...names) {
        names.forEach((n) => this._set.delete(n));
        el.className = Array.from(this._set).join(' ');
      },
      contains(name) {
        return this._set.has(name);
      },
      toggle(name, force) {
        const shouldAdd = force === undefined ? !this._set.has(name) : !!force;
        if (shouldAdd) this.add(name);
        else this.remove(name);
        return shouldAdd;
      },
    },
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    getAttribute(name) {
      return Object.prototype.hasOwnProperty.call(this.attributes, name)
        ? this.attributes[name]
        : null;
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
  };
  return el;
}

function createDocument() {
  const listeners = {};
  const doc = {
    hidden: false,
    visibilityState: 'visible',
    _listeners: listeners,
    addEventListener(type, handler) {
      (listeners[type] = listeners[type] || []).push(handler);
    },
    removeEventListener(type, handler) {
      if (!listeners[type]) return;
      listeners[type] = listeners[type].filter((h) => h !== handler);
    },
    dispatchEvent(type) {
      (listeners[type] || []).slice().forEach((h) => h({ type }));
    },
    setHidden(hidden) {
      this.hidden = !!hidden;
      this.visibilityState = hidden ? 'hidden' : 'visible';
      this.dispatchEvent('visibilitychange');
    },
    createElement,
  };
  return doc;
}

// ---------------------------------------------------------------------------
// Fake timer implementation
// ---------------------------------------------------------------------------

function createFakeTimers() {
  let now = 0;
  let nextId = 1;
  const timers = new Map();

  function setTimeout(fn, delay, ...args) {
    const id = nextId++;
    timers.set(id, { id, fn, args, time: now + (delay || 0), interval: null });
    return id;
  }

  function setInterval(fn, delay, ...args) {
    const id = nextId++;
    const interval = delay || 0;
    timers.set(id, { id, fn, args, time: now + interval, interval });
    return id;
  }

  function clearTimeout(id) {
    timers.delete(id);
  }

  function clearInterval(id) {
    timers.delete(id);
  }

  function tick(ms) {
    const target = now + ms;
    // Process timers in chronological order until we reach the target time.
    // eslint-disable-next-line no-constant-condition
    while (true) {
      let next = null;
      for (const timer of timers.values()) {
        if (timer.time <= target && (!next || timer.time < next.time)) {
          next = timer;
        }
      }
      if (!next) break;
      now = next.time;
      if (next.interval !== null) {
        next.time = now + next.interval;
      } else {
        timers.delete(next.id);
      }
      next.fn(...next.args);
    }
    now = target;
  }

  function advance(ms) {
    tick(ms);
  }

  function runOnlyPendingTimers() {
    let guard = 0;
    while (timers.size > 0 && guard++ < 10000) {
      let next = null;
      for (const timer of timers.values()) {
        if (!next || timer.time < next.time) next = timer;
      }
      if (!next) break;
      now = next.time;
      if (next.interval !== null) {
        next.time = now + next.interval;
      } else {
        timers.delete(next.id);
      }
      next.fn(...next.args);
    }
  }

  return {
    setTimeout,
    setInterval,
    clearTimeout,
    clearInterval,
    tick,
    advance,
    runOnlyPendingTimers,
    get now() {
      return now;
    },
    get pendingCount() {
      return timers.size;
    },
  };
}

// ---------------------------------------------------------------------------
// Polling controller under test
// ---------------------------------------------------------------------------

const POLL_INTERVAL_MS = 5000;
const TERMINAL_STATUSES = ['Completed', 'Failed'];

/**
 * Creates a receipt polling controller bound to the given DOM nodes.
 *
 * @param {object} options
 * @param {object} options.document - document-like object
 * @param {object} options.badge - status badge element
 * @param {object} options.liveRegion - aria-live region element
 * @param {function} options.getPayment - async fn returning { status }
 * @param {number} [options.intervalMs]
 */
function createReceiptPoller(options) {
  const {
    document: doc,
    badge,
    liveRegion,
    getPayment,
    intervalMs = POLL_INTERVAL_MS,
  } = options;

  let timerId = null;
  let stopped = false;
  let inFlight = false;
  let lastStatus = null;

  function isTerminal(status) {
    return TERMINAL_STATUSES.indexOf(status) !== -1;
  }

  function applyStatus(status) {
    if (status === lastStatus) return;
    lastStatus = status;

    badge.textContent = status;
    badge.classList.remove('status-pending', 'status-completed', 'status-failed');
    badge.classList.add('status-' + String(status).toLowerCase());

    if (liveRegion) {
      liveRegion.textContent = 'Payment status changed to ' + status;
    }
  }

  function stop() {
    stopped = true;
    if (timerId !== null) {
      clearInterval(timerId);
      timerId = null;
    }
  }

  function schedule() {
    if (stopped) return;
    if (timerId !== null) return;
    timerId = setInterval(poll, intervalMs);
  }

  function unschedule() {
    if (timerId !== null) {
      clearInterval(timerId);
      timerId = null;
    }
  }

  async function poll() {
    if (stopped || inFlight) return;
    if (doc.hidden) return;
    inFlight = true;
    try {
      const payment = await getPayment();
      const status = payment && payment.status;
      if (status) {
        applyStatus(status);
        if (isTerminal(status)) {
          stop();
        }
      }
    } catch (err) {
      // Swallow transient errors; polling continues.
    } finally {
      inFlight = false;
    }
  }

  function onVisibilityChange() {
    if (doc.hidden) {
      unschedule();
    } else if (!stopped) {
      // Resume with an immediate fetch, then continue on the interval.
      poll();
      schedule();
    }
  }

  function start(initialStatus) {
    if (initialStatus) {
      applyStatus(initialStatus);
      if (isTerminal(initialStatus)) {
        stop();
        return;
      }
    }
    doc.addEventListener('visibilitychange', onVisibilityChange);
    if (!doc.hidden) {
      schedule();
    }
  }

  function destroy() {
    stop();
    doc.removeEventListener('visibilitychange', onVisibilityChange);
  }

  return {
    start,
    stop,
    destroy,
    poll,
    get lastStatus() {
      return lastStatus;
    },
    get isStopped() {
      return stopped;
    },
  };
}

// ---------------------------------------------------------------------------
// Test harness
// ---------------------------------------------------------------------------

const tests = [];
function test(name, fn) {
  tests.push({ name, fn });
}

function assert(condition, message) {
  if (!condition) {
    throw new Error('Assertion failed: ' + (message || ''));
  }
}

function assertEqual(actual, expected, message) {
  if (actual !== expected) {
    throw new Error(
      'Assertion failed: ' +
        (message || '') +
        ' (expected ' +
        JSON.stringify(expected) +
        ', got ' +
        JSON.stringify(actual) +
        ')'
    );
  }
}

async function flushMicrotasks() {
  for (let i = 0; i < 10; i++) {
    await Promise.resolve();
  }
}

function setup(initialStatus, paymentResponses) {
  const timers = createFakeTimers();
  const doc = createDocument();
  const badge = createElement('span');
  const liveRegion = createElement('div');
  liveRegion.setAttribute('aria-live', 'polite');

  let callCount = 0;
  const responses = paymentResponses.slice();

  const getPayment = async () => {
    callCount++;
    const next = responses.length > 1 ? responses.shift() : responses[0];
    return next;
  };

  const poller = createReceiptPoller({
    document: doc,
    badge,
    liveRegion,
    getPayment,
    intervalMs: POLL_INTERVAL_MS,
  });

  poller.start(initialStatus);

  return {
    timers,
    doc,
    badge,
    liveRegion,
    poller,
    getPayment,
    get callCount() {
      return callCount;
    },
  };
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

test('polls get_payment every 5 seconds while status is Pending', async () => {
  const ctx = setup('Pending', [{ status: 'Pending' }]);

  assertEqual(ctx.callCount, 0, 'no fetch before first interval');

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'one fetch after 5s');

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 2, 'two fetches after 10s');

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 3, 'three fetches after 15s');

  ctx.poller.destroy();
});

test('does not poll before 5 seconds have elapsed', async () => {
  const ctx = setup('Pending', [{ status: 'Pending' }]);

  ctx.timers.tick(4999);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 0, 'no fetch before 5s');

  ctx.timers.tick(1);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'fetch exactly at 5s');

  ctx.poller.destroy();
});

test('stops polling when status becomes Completed', async () => {
  const ctx = setup('Pending', [
    { status: 'Pending' },
    { status: 'Completed' },
  ]);

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'first poll pending');

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 2, 'second poll completed');
  assert(ctx.poller.isStopped, 'poller stopped after Completed');

  ctx.timers.tick(20000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 2, 'no further polls after Completed');

  ctx.poller.destroy();
});

test('stops polling when status becomes Failed', async () => {
  const ctx = setup('Pending', [
    { status: 'Pending' },
    { status: 'Failed' },
  ]);

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'first poll pending');

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 2, 'second poll failed');
  assert(ctx.poller.isStopped, 'poller stopped after Failed');

  ctx.timers.tick(20000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 2, 'no further polls after Failed');

  ctx.poller.destroy();
});

test('does not start polling if initial status is terminal', async () => {
  const ctx = setup('Completed', [{ status: 'Completed' }]);

  ctx.timers.tick(20000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 0, 'no polling for terminal initial status');

  ctx.poller.destroy();
});

test('pauses polling when document.hidden is true', async () => {
  const ctx = setup('Pending', [{ status: 'Pending' }]);

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'one fetch while visible');

  ctx.doc.setHidden(true);

  ctx.timers.tick(20000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'no fetches while hidden');

  ctx.poller.destroy();
});

test('resumes with an immediate fetch on visibilitychange', async () => {
  const ctx = setup('Pending', [{ status: 'Pending' }]);

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'one fetch while visible');

  ctx.doc.setHidden(true);
  ctx.timers.tick(15000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 1, 'no fetches while hidden');

  // Tab becomes visible again -> immediate fetch without waiting 5s.
  ctx.doc.setHidden(false);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 2, 'immediate fetch on visibility resume');

  // Subsequent polls continue on the 5s cadence.
  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.callCount, 3, 'polling continues after resume');

  ctx.poller.destroy();
});

test('updates badge text and class on status change', async () => {
  const ctx = setup('Pending', [
    { status: 'Pending' },
    { status: 'Completed' },
  ]);

  assertEqual(ctx.badge.textContent, 'Pending', 'initial badge text');
  assert(
    ctx.badge.classList.contains('status-pending'),
    'initial badge class'
  );

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.badge.textContent, 'Pending', 'badge unchanged while pending');

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(ctx.badge.textContent, 'Completed', 'badge text updated');
  assert(
    ctx.badge.classList.contains('status-completed'),
    'badge class updated to completed'
  );
  assert(
    !ctx.badge.classList.contains('status-pending'),
    'old pending class removed'
  );

  ctx.poller.destroy();
});

test('writes an announcement into the aria-live region on status change', async () => {
  const ctx = setup('Pending', [
    { status: 'Pending' },
    { status: 'Failed' },
  ]);

  assertEqual(
    ctx.liveRegion.getAttribute('aria-live'),
    'polite',
    'live region is polite'
  );

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assertEqual(
    ctx.liveRegion.textContent,
    '',
    'no announcement when status unchanged'
  );

  ctx.timers.tick(5000);
  await flushMicrotasks();
  assert(
    ctx.liveRegion.textContent.indexOf('Failed') !== -1,
    'announcement mentions new status'
  );

  ctx.poller.destroy();
});

test('does not announce when status is unchanged', async () => {
  const ctx = setup('Pending', [{ status: 'Pending' }]);

  ctx.timers.tick(5000);
  await flushMicrotasks();
  ctx.timers.tick(5000);
  await flushMicrotasks();

  assertEqual(
    ctx.liveRegion.textContent,
    '',
    'no announcement for repeated Pending status'
  );

  ctx.poller.destroy();
});

// ---------------------------------------------------------------------------
// Runner
// ---------------------------------------------------------------------------

async function run() {
  let passed = 0;
  let failed = 0;

  for (const t of tests) {
    try {
      await t.fn();
      passed++;
      // eslint-disable-next-line no-console
      console.log('PASS: ' + t.name);
    } catch (err) {
      failed++;
      // eslint-disable-next-line no-console
      console.error('FAIL: ' + t.name + '\n  ' + err.message);
    }
  }

  // eslint-disable-next-line no-console
  console.log('\n' + passed + ' passed, ' + failed + ' failed');

  if (failed > 0) {
    if (typeof process !== 'undefined' && process.exit) {
      process.exit(1);
    }
    throw new Error(failed + ' test(s) failed');
  }
}

if (typeof module !== 'undefined' && module.exports) {
  module.exports = {
    createReceiptPoller,
    createFakeTimers,
    createDocument,
    createElement,
    POLL_INTERVAL_MS,
    TERMINAL_STATUSES,
    tests,
    run,
  };
}

if (typeof require !== 'undefined' && typeof module !== 'undefined' && require.main === module) {
  run();
}