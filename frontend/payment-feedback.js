/**
 * payment-feedback.js — success sound and haptics for a completed payment.
 *
 * Issue #1708. A payment that ends without any sensory confirmation feels
 * unreliable on a phone, where the page may look identical to the state a
 * second earlier. This module plays a short tone and vibrates once when a
 * payment has just gone through.
 *
 * The feedback is deliberately conservative:
 *   - it never plays when the user asked for reduced motion,
 *   - it never plays when the user turned the preference off,
 *   - it plays at most once per order per tab, so reloading a receipt is silent.
 *
 * Usage:
 *   import { playPaymentSuccessFeedback, maybePlayPaymentSuccessFeedback }
 *     from './payment-feedback.js';
 *
 *   // Play now (the caller already knows a payment just completed).
 *   playPaymentSuccessFeedback();
 *
 *   // Play only when the payment is recent and has not been announced yet.
 *   maybePlayPaymentSuccessFeedback(payment.paid_at);
 */

/** localStorage key holding the user's preference. Anything but "off" is on. */
export const PAYMENT_FEEDBACK_PREFERENCE_KEY = 'lf-payment-feedback';

/** Tone settings required by the issue. */
const SOUND_FREQUENCY_HZ = 880;
const SOUND_DURATION_MS = 200;
const SOUND_GAIN = 0.08;

/** Vibration pattern (milliseconds) used on devices that support it. */
const VIBRATION_PATTERN = [100];

/** A payment older than this is treated as history, not as a fresh success. */
const RECENT_PAYMENT_WINDOW_SECS = 120;

/** sessionStorage key prefix marking an order whose success was announced. */
const ANNOUNCED_PREFIX = 'lf-payment-feedback-';

/**
 * @returns {boolean} `true` unless the user turned the feedback off.
 */
export function isPaymentFeedbackEnabled() {
  try {
    return localStorage.getItem(PAYMENT_FEEDBACK_PREFERENCE_KEY) !== 'off';
  } catch {
    // Storage can be unavailable (private mode, blocked cookies).
    return true;
  }
}

/**
 * Stores the user's preference. A settings page can call this directly.
 *
 * @param {boolean} enabled
 */
export function setPaymentFeedbackEnabled(enabled) {
  try {
    if (enabled) {
      localStorage.removeItem(PAYMENT_FEEDBACK_PREFERENCE_KEY);
    } else {
      localStorage.setItem(PAYMENT_FEEDBACK_PREFERENCE_KEY, 'off');
    }
  } catch {
    // Nothing to persist if storage is blocked.
  }
}

/**
 * @returns {boolean} `true` when the user prefers reduced motion.
 */
function prefersReducedMotion() {
  try {
    return typeof window.matchMedia === 'function'
      && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch {
    return false;
  }
}

/**
 * Plays a short sine tone. Failures are swallowed: browsers block audio until
 * the user has interacted with the page, and a missing sound must not break
 * the receipt.
 */
function playSuccessTone() {
  const AudioContextCtor = window.AudioContext || window.webkitAudioContext;
  if (!AudioContextCtor) return;

  try {
    const context = new AudioContextCtor();
    const oscillator = context.createOscillator();
    const gain = context.createGain();
    const durationSecs = SOUND_DURATION_MS / 1000;

    oscillator.type = 'sine';
    oscillator.frequency.value = SOUND_FREQUENCY_HZ;

    // Short fade-out so the tone does not click at the end.
    gain.gain.setValueAtTime(SOUND_GAIN, context.currentTime);
    gain.gain.exponentialRampToValueAtTime(
      0.0001,
      context.currentTime + durationSecs
    );

    oscillator.connect(gain);
    gain.connect(context.destination);
    oscillator.start();
    oscillator.stop(context.currentTime + durationSecs);
    oscillator.onended = () => {
      context.close().catch(() => {});
    };
  } catch {
    // Audio is a nice-to-have; never let it break the page.
  }
}

/** Vibrates once on devices that expose the Vibration API. */
function vibrate() {
  try {
    if (typeof navigator.vibrate === 'function') {
      navigator.vibrate(VIBRATION_PATTERN);
    }
  } catch {
    // Vibration may be blocked by the browser or the device.
  }
}

/**
 * Plays the success tone and vibrates, if the user allows it.
 *
 * @returns {boolean} `true` when feedback was played.
 */
export function playPaymentSuccessFeedback() {
  if (!isPaymentFeedbackEnabled() || prefersReducedMotion()) {
    return false;
  }

  playSuccessTone();
  vibrate();
  return true;
}

/**
 * Marks an order as announced for this tab. Returns `false` when it was
 * already announced.
 *
 * @param {string} orderId
 * @returns {boolean}
 */
function claimAnnouncement(orderId) {
  if (!orderId) return true;
  try {
    const key = ANNOUNCED_PREFIX + orderId;
    if (sessionStorage.getItem(key) === '1') return false;
    sessionStorage.setItem(key, '1');
  } catch {
    // Without storage, allow the feedback.
  }
  return true;
}

/**
 * Plays the feedback only for a payment that just completed.
 *
 * @param {bigint|number|string} paidAt - Payment timestamp in seconds.
 * @param {string} [orderId] - Order id, used to announce each payment once.
 * @returns {boolean} `true` when feedback was played.
 */
export function maybePlayPaymentSuccessFeedback(paidAt, orderId) {
  if (paidAt === undefined || paidAt === null) return false;

  const paidAtSecs = Number(paidAt);
  if (!Number.isFinite(paidAtSecs)) return false;

  const ageSecs = Math.floor(Date.now() / 1000) - paidAtSecs;
  if (ageSecs < 0 || ageSecs > RECENT_PAYMENT_WINDOW_SECS) return false;

  if (!claimAnnouncement(orderId)) return false;

  return playPaymentSuccessFeedback();
}

// Non-module callers (older pages) can still reach the helper.
if (typeof window !== 'undefined') {
  window.LumenFlowPaymentFeedback = {
    isPaymentFeedbackEnabled,
    setPaymentFeedbackEnabled,
    playPaymentSuccessFeedback,
    maybePlayPaymentSuccessFeedback,
  };
}
