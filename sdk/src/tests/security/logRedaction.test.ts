import {
  REDACTED,
  redactString,
  redactSecrets,
  redactingLogger,
} from "../../security/logRedaction";

const STELLAR_SECRET = "SA" + "B".repeat(54);

describe("redactString", () => {
  it("redacts a Stellar secret key", () => {
    expect(redactString(`account=${STELLAR_SECRET} done`)).toBe(
      `account=${REDACTED} done`
    );
  });

  it("redacts a bearer authorization header but keeps the scheme", () => {
    expect(redactString("Authorization: Bearer abcdef123456ghijkl")).toBe(
      `Authorization: Bearer ${REDACTED}`
    );
  });

  it("redacts a PEM private key block", () => {
    const pem =
      "-----BEGIN PRIVATE KEY-----\nMIIBVprivatekeymaterial\n-----END PRIVATE KEY-----";
    expect(redactString(`key: ${pem}`)).toBe(`key: ${REDACTED}`);
  });

  it("redacts secret-looking assignments while keeping the field name", () => {
    expect(redactString("api_key=supersecretvalue123")).toBe(
      `api_key=${REDACTED}`
    );
  });

  it("leaves ordinary text untouched", () => {
    expect(redactString("payment 42 completed for merchant m_1")).toBe(
      "payment 42 completed for merchant m_1"
    );
  });
});

describe("redactSecrets", () => {
  it("replaces values under known secret keys wholesale", () => {
    const input = {
      merchantId: "m_1",
      authorization: "Bearer xyz",
      nested: { password: "hunter2", note: "ok" },
    };
    expect(redactSecrets(input)).toEqual({
      merchantId: "m_1",
      authorization: REDACTED,
      nested: { password: REDACTED, note: "ok" },
    });
  });

  it("scrubs secrets embedded in string values and arrays", () => {
    const out = redactSecrets({ logs: [`seed ${STELLAR_SECRET}`] });
    expect(out.logs[0]).toBe(`seed ${REDACTED}`);
  });

  it("redacts every canonical sensitive field at any nesting depth", () => {
    const input = {
      privateKey: STELLAR_SECRET,
      secret: "webhook-secret-value",
      signature: "0xdeadbeefsignature",
      authorization: "Bearer abcdef123456ghijkl",
      password: "hunter2",
      nested: {
        privateKey: STELLAR_SECRET,
        secret: "nested-secret",
        signature: "nested-signature",
        authorization: "Basic dXNlcjpwYXNz",
        password: "nested-password",
        safe: "keep-me",
      },
    };
    expect(redactSecrets(input)).toEqual({
      privateKey: REDACTED,
      secret: REDACTED,
      signature: REDACTED,
      authorization: REDACTED,
      password: REDACTED,
      nested: {
        privateKey: REDACTED,
        secret: REDACTED,
        signature: REDACTED,
        authorization: REDACTED,
        password: REDACTED,
        safe: "keep-me",
      },
    });
  });

  it("redacts canonical sensitive fields inside arrays of objects", () => {
    const out = redactSecrets({
      entries: [
        { privateKey: STELLAR_SECRET, id: 1 },
        { secret: "s", signature: "sig", id: 2 },
        { authorization: "Bearer tok", password: "pw", id: 3 },
      ],
    });
    expect(out).toEqual({
      entries: [
        { privateKey: REDACTED, id: 1 },
        { secret: REDACTED, signature: REDACTED, id: 2 },
        { authorization: REDACTED, password: REDACTED, id: 3 },
      ],
    });
  });

  it("redacts sensitive fields in header maps regardless of case", () => {
    const out = redactSecrets({
      headers: {
        Authorization: "Bearer abcdef123456ghijkl",
        "X-Webhook-Secret": "whsec_123",
        "X-Signature": "sha256=deadbeef",
        "X-Request-Id": "req-1",
      },
    });
    expect(out).toEqual({
      headers: {
        Authorization: REDACTED,
        "X-Webhook-Secret": REDACTED,
        "X-Signature": REDACTED,
        "X-Request-Id": "req-1",
      },
    });
  });

  it("scrubs canonical sensitive fields interpolated into strings", () => {
    const line =
      `privateKey=${STELLAR_SECRET} secret=webhooksecret ` +
      `signature=0xdeadbeef authorization=Bearer abcdef123456ghijkl password=hunter2`;
    const out = redactSecrets({ message: line });
    expect(out.message).not.toContain(STELLAR_SECRET);
    expect(out.message).not.toContain("webhooksecret");
    expect(out.message).not.toContain("0xdeadbeef");
    expect(out.message).not.toContain("abcdef123456ghijkl");
    expect(out.message).not.toContain("hunter2");
    expect(out.message).toContain(`privateKey=${REDACTED}`);
    expect(out.message).toContain(`secret=${REDACTED}`);
    expect(out.message).toContain(`signature=${REDACTED}`);
    expect(out.message).toContain(`password=${REDACTED}`);
  });

  it("does not mutate the input", () => {
    const input = { password: "p" };
    redactSecrets(input);
    expect(input.password).toBe("p");
  });

  it("handles circular references", () => {
    const a: Record<string, unknown> = { name: "a" };
    a.self = a;
    expect(() => redactSecrets(a)).not.toThrow();
  });

  it("redacts the string form of Error objects", () => {
    const out = redactSecrets(new Error(`failed with ${STELLAR_SECRET}`));
    expect(String(out)).toContain(REDACTED);
  });
});

describe("redactingLogger", () => {
  it("redacts every argument before passing them to the sink", () => {
    const calls: unknown[][] = [];
    const log = redactingLogger((...args: unknown[]) => calls.push(args));
    log("payment failed", { authorization: "Bearer secret" });
    expect(calls[0]).toEqual([
      "payment failed",
      { authorization: REDACTED },
    ]);
  });

  it("redacts private keys and raw payloads in structured log entries", () => {
    const calls: unknown[][] = [];
    const log = redactingLogger((...args: unknown[]) => calls.push(args));
    log({
      level: "info",
      correlationId: "c-1",
      operation: "submitPayment",
      duration_ms: 12,
      privateKey: STELLAR_SECRET,
      rawPayload: { api_key: "supersecretvalue123", note: "ok" },
    });
    expect(calls[0]).toEqual([
      {
        level: "info",
        correlationId: "c-1",
        operation: "submitPayment",
        duration_ms: 12,
        privateKey: REDACTED,
        rawPayload: { api_key: REDACTED, note: "ok" },
      },
    ]);
  });

  it("scrubs secrets embedded in raw payload strings", () => {
    const calls: unknown[][] = [];
    const log = redactingLogger((...args: unknown[]) => calls.push(args));
    log({ rawPayload: `signed with ${STELLAR_SECRET}` });
    expect(calls[0]).toEqual([{ rawPayload: `signed with ${REDACTED}` }]);
  });

  it("redacts all canonical sensitive fields in nested structured entries", () => {
    const calls: unknown[][] = [];
    const log = redactingLogger((...args: unknown[]) => calls.push(args));
    log({
      level: "error",
      operation: "relayWebhook",
      privateKey: STELLAR_SECRET,
      secret: "whsec_123",
      signature: "sha256=deadbeef",
      authorization: "Bearer abcdef123456ghijkl",
      password: "hunter2",
      context: {
        headers: { Authorization: "Bearer abcdef123456ghijkl" },
        attempts: [{ secret: "whsec_123", signature: "sha256=deadbeef" }],
      },
    });
    const captured = JSON.stringify(calls[0]);
    expect(captured).not.toContain(STELLAR_SECRET);
    expect(captured).not.toContain("whsec_123");
    expect(captured).not.toContain("deadbeef");
    expect(captured).not.toContain("abcdef123456ghijkl");
    expect(captured).not.toContain("hunter2");
    expect(calls[0]).toEqual([
      {
        level: "error",
        operation: "relayWebhook",
        privateKey: REDACTED,
        secret: REDACTED,
        signature: REDACTED,
        authorization: REDACTED,
        password: REDACTED,
        context: {
          headers: { Authorization: REDACTED },
          attempts: [{ secret: REDACTED, signature: REDACTED }],
        },
      },
    ]);
  });

  it("integration: redacts an injected log line containing a secret before output", () => {
    const captured: string[] = [];
    const sink = (...args: unknown[]) => {
      captured.push(args.map((a) => (typeof a === "string" ? a : JSON.stringify(a))).join(" "));
    };
    const log = redactingLogger(sink);

    log(
      `webhook relay failed: privateKey=${STELLAR_SECRET} ` +
        `secret=whsec_123 signature=sha256=deadbeef ` +
        `authorization=Bearer abcdef123456ghijkl password=hunter2`
    );
    log({
      level: "warn",
      operation: "eventPoller",
      secret: "whsec_123",
      message: `poll failed with ${STELLAR_SECRET}`,
    });

    expect(captured).toHaveLength(2);
    const output = captured.join("\n");
    expect(output).not.toContain(STELLAR_SECRET);
    expect(output).not.toContain("whsec_123");
    expect(output).not.toContain("deadbeef");
    expect(output).not.toContain("abcdef123456ghijkl");
    expect(output).not.toContain("hunter2");
    expect(output).toContain(REDACTED);
  });
});
