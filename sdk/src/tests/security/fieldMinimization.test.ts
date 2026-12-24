import {
  minimizeMerchantRecord,
  minimizePayerRecord,
  minimizeWebhookPayload,
  getWebhookPiiFields,
} from "../../security/fieldMinimization";

const merchant = {
  id: "m_1",
  displayName: "Acme",
  logoUrl: "https://x/y.png",
  country: "DE",
  email: "owner@acme.example",
  walletAddress: "GABC1234567890XYZ",
  taxId: "DE123456789",
  createdAt: "2026-01-01",
};

describe("minimizeMerchantRecord", () => {
  it("exposes only public fields to a public audience", () => {
    expect(minimizeMerchantRecord(merchant, "public")).toEqual({
      id: "m_1",
      displayName: "Acme",
      logoUrl: "https://x/y.png",
      country: "DE",
    });
  });

  it("masks identifier fields for a partner audience and drops unknown fields", () => {
    const out = minimizeMerchantRecord(merchant, "partner");
    expect(out.taxId).toBeUndefined();
    expect(out.email).toBe("ow***@acme.example");
    expect(String(out.walletAddress)).toMatch(/^GA\*+0XYZ$/);
  });

  it("returns the full record for internal use", () => {
    expect(minimizeMerchantRecord(merchant, "internal")).toEqual(merchant);
  });

  it("can opt out of masking", () => {
    const out = minimizeMerchantRecord(merchant, "partner", {
      maskIdentifiers: false,
    });
    expect(out.email).toBe("owner@acme.example");
  });

  it("throws on an unknown audience or non-object record", () => {
    // @ts-expect-error invalid audience
    expect(() => minimizeMerchantRecord(merchant, "nope")).toThrow();
    // @ts-expect-error invalid record
    expect(() => minimizeMerchantRecord(null, "public")).toThrow();
  });
});

describe("minimizePayerRecord", () => {
  it("exposes only the id publicly", () => {
    expect(
      minimizePayerRecord(
        { id: "p_1", email: "a@b.example", walletAddress: "GXYZ" },
        "public"
      )
    ).toEqual({ id: "p_1" });
  });
});

describe("minimizeWebhookPayload", () => {
  const payload = {
    eventId: "evt_1",
    eventType: "payment.completed",
    createdAt: "2026-01-01T00:00:00Z",
    merchantId: "m_1",
    payerAddress: "GABC1234567890XYZ",
    memo: "invoice 42",
    amount: "100.00",
    asset: "USDC",
    status: "completed",
    internalRiskScore: 12,
    debugTrace: "trace",
  };

  it("keeps only allow-listed fields for payment.completed", () => {
    const out = minimizeWebhookPayload(payload, "payment.completed");
    expect(out).toEqual({
      eventId: "evt_1",
      eventType: "payment.completed",
      createdAt: "2026-01-01T00:00:00Z",
      merchantId: "m_1",
      payerAddress: "GABC1234567890XYZ",
      memo: "invoice 42",
      amount: "100.00",
      asset: "USDC",
      status: "completed",
    });
    expect(out.internalRiskScore).toBeUndefined();
    expect(out.debugTrace).toBeUndefined();
  });

  it("drops payment-specific fields for merchant.updated", () => {
    const out = minimizeWebhookPayload(
      {
        ...payload,
        eventType: "merchant.updated",
        displayName: "Acme",
        country: "DE",
      },
      "merchant.updated"
    );
    expect(out).toEqual({
      eventId: "evt_1",
      eventType: "merchant.updated",
      createdAt: "2026-01-01T00:00:00Z",
      merchantId: "m_1",
      displayName: "Acme",
      country: "DE",
    });
    expect(out.payerAddress).toBeUndefined();
    expect(out.memo).toBeUndefined();
    expect(out.amount).toBeUndefined();
  });

  it("preserves required non-PII fields for refund.created", () => {
    const out = minimizeWebhookPayload(
      {
        ...payload,
        eventType: "refund.created",
        refundId: "rf_1",
        originalPaymentId: "pay_1",
      },
      "refund.created"
    );
    expect(out.eventId).toBe("evt_1");
    expect(out.eventType).toBe("refund.created");
    expect(out.merchantId).toBe("m_1");
    expect(out.refundId).toBe("rf_1");
    expect(out.originalPaymentId).toBe("pay_1");
    expect(out.amount).toBe("100.00");
    expect(out.asset).toBe("USDC");
    expect(out.payerAddress).toBe("GABC1234567890XYZ");
    expect(out.memo).toBe("invoice 42");
    expect(out.debugTrace).toBeUndefined();
  });

  it("returns an empty object for an unknown event type", () => {
    expect(minimizeWebhookPayload(payload, "unknown.event")).toEqual({});
  });

  it("throws on a non-object payload", () => {
    // @ts-expect-error invalid payload
    expect(() => minimizeWebhookPayload(null, "payment.completed")).toThrow();
  });
});

describe("getWebhookPiiFields", () => {
  it("identifies payer address and memo as PII", () => {
    const pii = getWebhookPiiFields("payment.completed");
    expect(pii).toEqual(expect.arrayContaining(["payerAddress", "memo"]));
  });

  it("does not classify non-PII fields as PII", () => {
    const pii = getWebhookPiiFields("payment.completed");
    expect(pii).not.toContain("eventId");
    expect(pii).not.toContain("merchantId");
    expect(pii).not.toContain("amount");
    expect(pii).not.toContain("asset");
    expect(pii).not.toContain("status");
  });

  it("returns no PII fields for events that carry none", () => {
    expect(getWebhookPiiFields("merchant.updated")).toEqual([]);
  });
});
