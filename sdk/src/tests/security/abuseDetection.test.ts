import { AbuseDetector, SuspiciousActivityEvent } from "../../security/abuseDetection";

describe("AbuseDetector", () => {
  let clock: number;
  const now = () => clock;

  beforeEach(() => {
    clock = 0;
  });

  const hit = (d: AbuseDetector, over: Partial<{ source: string; target: string; failed: boolean }> = {}) =>
    d.record({ source: "s1", target: "link-1", failed: false, ...over });

  it("returns ok for low-volume traffic", () => {
    const d = new AbuseDetector({ now });
    for (let i = 0; i < 5; i++) hit(d);
    expect(d.verdict("s1").severity).toBe("ok");
  });

  it("flags a request burst as suspicious then abusive", () => {
    const d = new AbuseDetector({
      suspiciousCount: 10,
      abusiveCount: 20,
      now,
    });
    let last;
    for (let i = 0; i < 12; i++) last = hit(d);
    expect(last!.severity).toBe("suspicious");
    for (let i = 0; i < 10; i++) last = hit(d);
    expect(last!.severity).toBe("abusive");
  });

  it("flags a high failure ratio as abusive (card testing / probing)", () => {
    const d = new AbuseDetector({
      minSampleForRatio: 10,
      failureRatio: 0.7,
      suspiciousCount: 100,
      abusiveCount: 100,
      now,
    });
    let last;
    for (let i = 0; i < 12; i++) last = hit(d, { failed: true });
    expect(last!.severity).toBe("abusive");
    expect(last!.reason).toContain("failure rate");
  });

  it("flags enumeration across many distinct targets", () => {
    const d = new AbuseDetector({
      distinctTargets: 5,
      suspiciousCount: 100,
      abusiveCount: 100,
      now,
    });
    let last;
    for (let i = 0; i < 6; i++) last = hit(d, { target: `link-${i}` });
    expect(last!.severity).toBe("abusive");
    expect(last!.reason).toContain("distinct targets");
  });

  it("resets the verdict once the burst window rolls over", () => {
    const d = new AbuseDetector({ windowMs: 10_000, suspiciousCount: 3, abusiveCount: 5, now });
    for (let i = 0; i < 4; i++) hit(d);
    expect(d.verdict("s1").severity).toBe("suspicious");
    clock += 10_001;
    expect(d.verdict("s1").severity).toBe("ok");
  });

  it("tracks sources independently", () => {
    const d = new AbuseDetector({ abusiveCount: 3, suspiciousCount: 3, now });
    for (let i = 0; i < 4; i++) hit(d, { source: "attacker" });
    expect(d.verdict("attacker").severity).toBe("abusive");
    expect(d.verdict("normal").severity).toBe("ok");
  });

  describe("payment abuse rules", () => {
    const FIVE_MINUTES = 5 * 60 * 1000;
    const ONE_DAY = 24 * 60 * 60 * 1000;

    const pay = (
      d: AbuseDetector,
      over: Partial<{ payer: string; merchant: string; amount: number }> = {},
    ) =>
      d.recordPayment({
        payer: "payer-1",
        merchant: "merchant-1",
        amount: 100,
        ...over,
      });

    it("does not flag 20 payments from one payer within 5 minutes", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      for (let i = 0; i < 20; i++) {
        clock = i * 1000;
        pay(d);
      }

      expect(events).toHaveLength(0);
    });

    it("flags the 21st payment from one payer within 5 minutes as PAYMENT_VELOCITY_EXCEEDED", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      for (let i = 0; i < 20; i++) {
        clock = i * 1000;
        pay(d);
      }
      expect(events).toHaveLength(0);

      clock = 20 * 1000;
      pay(d);

      expect(events).toHaveLength(1);
      expect(events[0].reasonCode).toBe("PAYMENT_VELOCITY_EXCEEDED");
      expect(events[0].accountId).toBe("payer-1");
      expect(clock - 20 * 1000).toBeLessThan(FIVE_MINUTES);
    });

    it("does not flag a merchant with a refund rate of exactly 90% over 24 hours", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      for (let i = 0; i < 10; i++) {
        clock = i * 1000;
        pay(d, { payer: `payer-${i}`, merchant: "merchant-1" });
      }
      for (let i = 0; i < 9; i++) {
        clock = 20_000 + i * 1000;
        d.recordRefund({
          payer: `payer-${i}`,
          merchant: "merchant-1",
          amount: 100,
          originalPaymentAt: clock - 120_000,
        });
      }

      expect(events.filter((e) => e.reasonCode === "HIGH_REFUND_RATE")).toHaveLength(0);
    });

    it("flags a merchant with a refund rate above 90% over 24 hours as HIGH_REFUND_RATE", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      for (let i = 0; i < 10; i++) {
        clock = i * 1000;
        pay(d, { payer: `payer-${i}`, merchant: "merchant-1" });
      }
      for (let i = 0; i < 10; i++) {
        clock = 20_000 + i * 1000;
        d.recordRefund({
          payer: `payer-${i}`,
          merchant: "merchant-1",
          amount: 100,
          originalPaymentAt: clock - 120_000,
        });
      }

      const flagged = events.filter((e) => e.reasonCode === "HIGH_REFUND_RATE");
      expect(flagged.length).toBeGreaterThan(0);
      expect(flagged[0].accountId).toBe("merchant-1");
      expect(clock).toBeLessThan(ONE_DAY);
    });

    it("does not flag a refund exactly 60 seconds after the payment", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      clock = 0;
      pay(d);
      clock = 60_000;
      d.recordRefund({
        payer: "payer-1",
        merchant: "merchant-1",
        amount: 100,
        originalPaymentAt: 0,
      });

      expect(events.filter((e) => e.reasonCode === "RAPID_PAYMENT_REFUND_ROUND_TRIP")).toHaveLength(0);
    });

    it("flags a refund within 60 seconds of the payment as RAPID_PAYMENT_REFUND_ROUND_TRIP", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      clock = 0;
      pay(d);
      clock = 30_000;
      d.recordRefund({
        payer: "payer-1",
        merchant: "merchant-1",
        amount: 100,
        originalPaymentAt: 0,
      });

      const flagged = events.filter((e) => e.reasonCode === "RAPID_PAYMENT_REFUND_ROUND_TRIP");
      expect(flagged).toHaveLength(1);
      expect(flagged[0].accountId).toBe("payer-1");
    });

    it("evicts events older than the sliding window so the detector recovers", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      for (let i = 0; i < 21; i++) {
        clock = i * 1000;
        pay(d);
      }
      expect(events.filter((e) => e.reasonCode === "PAYMENT_VELOCITY_EXCEEDED").length).toBeGreaterThan(0);

      const before = events.length;
      clock += FIVE_MINUTES + 1;
      pay(d);
      expect(events.length).toBe(before);
    });

    it("invokes onSuspiciousActivity with reason code and account identifiers for each flagged event", () => {
      const events: SuspiciousActivityEvent[] = [];
      const d = new AbuseDetector({ now, onSuspiciousActivity: (e) => events.push(e) });

      for (let i = 0; i < 21; i++) {
        clock = i * 1000;
        pay(d, { payer: "payer-velocity", merchant: "merchant-1" });
      }

      const velocity = events.filter((e) => e.reasonCode === "PAYMENT_VELOCITY_EXCEEDED");
      expect(velocity.length).toBeGreaterThan(0);
      for (const e of velocity) {
        expect(e.reasonCode).toBe("PAYMENT_VELOCITY_EXCEEDED");
        expect(e.accountId).toBe("payer-velocity");
        expect(e.timestamp).toBeGreaterThanOrEqual(0);
      }

      clock = 100_000;
      pay(d, { payer: "payer-roundtrip", merchant: "merchant-2" });
      clock = 100_000 + 10_000;
      d.recordRefund({
        payer: "payer-roundtrip",
        merchant: "merchant-2",
        amount: 100,
        originalPaymentAt: 100_000,
      });

      const roundTrip = events.filter((e) => e.reasonCode === "RAPID_PAYMENT_REFUND_ROUND_TRIP");
      expect(roundTrip).toHaveLength(1);
      expect(roundTrip[0].accountId).toBe("payer-roundtrip");
      expect(roundTrip[0].merchantId).toBe("merchant-2");
    });
  });
});
