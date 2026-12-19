/**
 * LumenFlow Mock Contract Server
 *
 * A lightweight Node.js HTTP server that mimics the LumenFlow Soroban
 * contract RPC responses for E2E testing.  It maintains in-memory state
 * that can be seeded and reset via helper endpoints.
 *
 * Port: process.env.PORT (default 8080)
 */

const http = require("http");

const PORT = parseInt(process.env.PORT || "8080", 10);

// ── Admin IP allowlist ────────────────────────────────────────────────────────
//
// Comma-separated list of CIDRs (or bare IPs) permitted to reach admin routes.
// Example: ADMIN_IP_ALLOWLIST="127.0.0.1/32,10.0.0.0/8,::1/128"
// When unset, admin routes are reachable only from loopback addresses.

const ADMIN_IP_ALLOWLIST_ENV = process.env.ADMIN_IP_ALLOWLIST;

function parseIPv4(ip) {
  const parts = ip.split(".");
  if (parts.length !== 4) return null;
  const nums = parts.map((p) => (/^\d+$/.test(p) ? parseInt(p, 10) : NaN));
  if (nums.some((n) => Number.isNaN(n) || n < 0 || n > 255)) return null;
  return nums;
}

function ipv4ToInt(ip) {
  const nums = parseIPv4(ip);
  if (!nums) return null;
  return ((nums[0] << 24) >>> 0) + (nums[1] << 16) + (nums[2] << 8) + nums[3];
}

function normalizeIp(ip) {
  if (!ip) return "";
  // Strip IPv4-mapped IPv6 prefix (::ffff:127.0.0.1 → 127.0.0.1)
  if (ip.startsWith("::ffff:")) return ip.slice(7);
  return ip;
}

function parseCidr(entry) {
  const trimmed = entry.trim();
  if (!trimmed) return null;

  const [addr, prefixRaw] = trimmed.split("/");
  const ip = normalizeIp(addr);

  if (ip.includes(":")) {
    // IPv6: support exact-match entries only (no prefix math)
    if (prefixRaw !== undefined && prefixRaw !== "128") return null;
    return { family: 6, ip };
  }

  const base = ipv4ToInt(ip);
  if (base === null) return null;

  const prefix = prefixRaw === undefined ? 32 : parseInt(prefixRaw, 10);
  if (Number.isNaN(prefix) || prefix < 0 || prefix > 32) return null;

  const mask = prefix === 0 ? 0 : (0xffffffff << (32 - prefix)) >>> 0;
  return { family: 4, network: (base & mask) >>> 0, mask };
}

function parseAllowlist(raw) {
  const source = raw === undefined || raw === null ? "127.0.0.1/32,::1/128" : raw;
  return source
    .split(",")
    .map(parseCidr)
    .filter((entry) => entry !== null);
}

let adminAllowlist = parseAllowlist(ADMIN_IP_ALLOWLIST_ENV);

function setAdminAllowlist(raw) {
  adminAllowlist = parseAllowlist(raw);
}

function ipMatchesEntry(ip, entry) {
  if (entry.family === 6) return ip === entry.ip;
  const value = ipv4ToInt(ip);
  if (value === null) return false;
  return ((value & entry.mask) >>> 0) === entry.network;
}

function isIpAllowed(ip) {
  const normalized = normalizeIp(ip);
  if (!normalized) return false;
  return adminAllowlist.some((entry) => ipMatchesEntry(normalized, entry));
}

function getClientIp(req) {
  // Prefer the socket address; honour X-Forwarded-For only for the first hop.
  const forwarded = req.headers["x-forwarded-for"];
  if (typeof forwarded === "string" && forwarded.length > 0) {
    return normalizeIp(forwarded.split(",")[0].trim());
  }
  return normalizeIp(req.socket && req.socket.remoteAddress);
}

function adminIpGuard(req, res) {
  if (isIpAllowed(getClientIp(req))) return true;
  // 403 (not 401) so callers cannot infer whether admin auth exists.
  json(res, 403, { error: "Forbidden" });
  return false;
}

// ── In-memory state ───────────────────────────────────────────────────────────

let state = {
  /** @type {Map<string, object>} orderId → payment */
  payments: new Map(),
  /** @type {Map<string, object>} address → merchant */
  merchants: new Map(),
  /** @type {Map<string, object>} refundId → refund */
  refunds: new Map(),
  /** @type {Map<string, object>} keyId → apiKey */
  apiKeys: new Map(),
  /** @type {Map<string, object>} keyId → rate limit window */
  rateLimits: new Map(),
  /** @type {Map<string, object>} escrowId → escrow */
  escrows: new Map(),
};

const RATE_LIMIT_MAX = 100;
const RATE_LIMIT_WINDOW_MS = 60 * 1000;

function resetState() {
  state.payments = new Map();
  state.merchants = new Map();
  state.refunds = new Map();
  state.apiKeys = new Map();
  state.rateLimits = new Map();
  state.escrows = new Map();
}

function generateApiKey() {
  const chars = "abcdefghijklmnopqrstuvwxyz0123456789";
  let key = "lf_";
  for (let i = 0; i < 40; i++) {
    key += chars[Math.floor(Math.random() * chars.length)];
  }
  return key;
}

function generateKeyId() {
  return `key_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
}

/**
 * Resolve the API key record from an Authorization header.
 * Returns { apiKey } on success or { status, body } on failure.
 */
function authenticate(req) {
  const header = req.headers["authorization"] || "";
  const match = /^Bearer\s+(.+)$/i.exec(header.trim());
  if (!match) {
    return {
      status: 401,
      body: { error: "Unauthorized", message: "Missing or malformed Authorization header" },
    };
  }

  const token = match[1].trim();
  for (const apiKey of state.apiKeys.values()) {
    if (apiKey.key === token) {
      if (apiKey.revoked) {
        return {
          status: 401,
          body: { error: "Unauthorized", message: "API key has been revoked" },
        };
      }
      return { apiKey };
    }
  }

  return {
    status: 401,
    body: { error: "Unauthorized", message: "Invalid API key" },
  };
}

/**
 * Apply a fixed-window rate limit per API key.
 * Returns null when allowed, or a { status, body } response when limited.
 */
function checkRateLimit(apiKey) {
  const now = Date.now();
  let window = state.rateLimits.get(apiKey.id);

  if (!window || now - window.start >= RATE_LIMIT_WINDOW_MS) {
    window = { start: now, count: 0 };
    state.rateLimits.set(apiKey.id, window);
  }

  window.count += 1;

  if (window.count > RATE_LIMIT_MAX) {
    return {
      status: 429,
      body: {
        error: "TooManyRequests",
        message: `Rate limit exceeded: ${RATE_LIMIT_MAX} requests per minute`,
      },
    };
  }

  return null;
}
=======

// ── HTTP utilities ────────────────────────────────────────────────────────────

function readBody(req) {
  return new Promise((resolve, reject) => {
    let data = "";
    req.on("data", (chunk) => (data += chunk));
    req.on("end", () => {
      try {
        resolve(data ? JSON.parse(data) : {});
      } catch (e) {
        reject(e);
      }
    });
    req.on("error", reject);
  });
}

function json(res, status, body) {
  const payload = JSON.stringify(body);
  res.writeHead(status, {
    "Content-Type": "application/json",
    "Content-Length": Buffer.byteLength(payload),
    "Access-Control-Allow-Origin": "*",
  });
  res.end(payload);
}

function notFound(res) {
  json(res, 404, { error: "Not found" });
}

function badRequest(res, message) {
  json(res, 400, { error: "BadRequest", message });
}

// ── Route handlers ────────────────────────────────────────────────────────────

const routes = {
  // Health check
  "GET /health": (_req, res) => json(res, 200, { ok: true }),

  // ── Seed endpoints ──────────────────────────────────────────────────────────
  "POST /mock/reset": (_req, res) => {
    resetState();
    json(res, 200, { ok: true });
  },

  "POST /mock/seed/payment": async (req, res) => {
    const body = await readBody(req);
    if (!body.order_id) return badRequest(res, "order_id required");
    state.payments.set(body.order_id, { ...body, refunds: body.refunds || [] });
    json(res, 201, { ok: true });
  },

  "POST /mock/seed/merchant": async (req, res) => {
    const body = await readBody(req);
    if (!body.address) return badRequest(res, "address required");
    state.merchants.set(body.address, body);
    json(res, 201, { ok: true });
  },

  // ── Admin: merchant API keys ────────────────────────────────────────────────

  "POST /admin/merchant-keys": async (req, res) => {
    const body = await readBody(req);
    if (!body.merchant_address) {
      return badRequest(res, "merchant_address required");
    }

    const id = generateKeyId();
    const apiKey = {
      id,
      key: generateApiKey(),
      merchant_address: body.merchant_address,
      label: body.label || null,
      revoked: false,
      created_at: new Date().toISOString(),
    };

    state.apiKeys.set(id, apiKey);
    json(res, 201, {
      id: apiKey.id,
      key: apiKey.key,
      merchant_address: apiKey.merchant_address,
      label: apiKey.label,
      created_at: apiKey.created_at,
    });
  },

  "DELETE /admin/merchant-keys": (req, res) => {
    // Route matched without an :id segment
    badRequest(res, "key id required");
  },

  "DELETE /admin/merchant-keys/:id": (req, res) => {
    const url = new URL(req.url, `http://localhost:${PORT}`);
    const id = url.pathname.split("/").pop();
    const apiKey = state.apiKeys.get(id);
    if (!apiKey) {
      return json(res, 404, { error: "NotFound", message: `No API key found for id: ${id}` });
    }
    apiKey.revoked = true;
    json(res, 200, { ok: true, id, revoked: true });
  },

  // ── Seed endpoints ──────────────────────────────────────────────────────────

  "POST /mock/seed/refund": async (req, res) => {
    const body = await readBody(req);
    if (!body.refund_id) return badRequest(res, "refund_id required");
    state.refunds.set(body.refund_id, body);
    // Also attach to the payment
    const payment = state.payments.get(body.order_id);
    if (payment) {
      payment.refunds = payment.refunds || [];
      payment.refunds.push(body);
    }
    json(res, 201, { ok: true });
  },

  "POST /mock/seed/escrow": async (req, res) => {
    const body = await readBody(req);
    if (!body.escrow_id) return badRequest(res, "escrow_id required");
    const escrow = {
      escrow_id: body.escrow_id,
      payer: body.payer || null,
      merchant: body.merchant || null,
      amount: body.amount || 0,
      unlock_at: body.unlock_at || 0,
      status: body.status || "Pending",
      funds_returned: body.funds_returned || false,
    };
    state.escrows.set(escrow.escrow_id, escrow);
    json(res, 201, { ok: true, escrow_id: escrow.escrow_id });
  },

  // ── Contract simulation endpoints ───────────────────────────────────────────

  "POST /mock/contract/initiate_refund": async (req, res) => {
    const body = await readBody(req);
    const { refund_id, order_id, amount, reason, caller } = body;

    if (!refund_id || !order_id || !amount || !reason || !caller) {
      return badRequest(res, "refund_id, order_id, amount, reason, caller required");
    }

    const payment = state.payments.get(order_id);
    if (!payment) {
      return json(res, 400, {
        error: "ContractError",
        code: "PaymentNotFound",
        message: `No payment found for order_id: ${order_id}`,
      });
    }

    // Check refund window (30 days)
    const thirtyDays = 30 * 24 * 60 * 60;
    if (Date.now() / 1000 - payment.paid_at > thirtyDays) {
      return json(res, 400, {
        error: "ContractError",
        code: "RefundWindowExpired",
        message: "Refund window has expired for this order.",
      });
    }

    // Check amount
    const alreadyRefunded = (payment.refunds || [])
      .filter((r) => r.status === "Executed")
      .reduce((sum, r) => sum + r.amount, 0);

    if (alreadyRefunded + amount > payment.amount) {
      return json(res, 400, {
        error: "ContractError",
        code: "RefundExceedsOriginal",
        message: "Total refunds would exceed the original payment amount.",
      });
    }

    const refund = {
      refund_id,
      order_id,
      amount,
      reason,
      status: "Pending",
      initiator: caller,
    };

    state.refunds.set(refund_id, refund);
    payment.refunds = payment.refunds || [];
    payment.refunds.push(refund);

    json(res, 200, { ok: true, refund_id });
  },

  "POST /mock/contract/approve_refund": async (req, res) => {
    const body = await readBody(req);
    const { refund_id, caller } = body;

    if (!refund_id || !caller) {
      return badRequest(res, "refund_id and caller required");
    }

    const refund = state.refunds.get(refund_id);
    if (!refund) {
      return json(res, 400, {
        error: "ContractError",
        code: "RefundNotFound",
        message: `No refund found for refund_id: ${refund_id}`,
      });
    }

    if (refund.status !== "Pending") {
      return json(res, 400, {
        error: "ContractError",
        code: "InvalidRefundState",
        message: `Refund is in state ${refund.status}, expected Pending`,
      });
    }

    refund.status = "Approved";
    json(res, 200, { ok: true, refund_id });
  },

  "POST /mock/contract/execute_refund": async (req, res) => {
    const body = await readBody(req);
    const { refund_id } = body;

    if (!refund_id) return badRequest(res, "refund_id required");

    const refund = state.refunds.get(refund_id);
    if (!refund) {
      return json(res, 400, {
        error: "ContractError",
        code: "RefundNotFound",
        message: `No refund found for refund_id: ${refund_id}`,
      });
    }

    if (refund.status !== "Approved") {
      return json(res, 400, {
        error: "ContractError",
        code: "InvalidRefundState",
        message: `Refund is in state ${refund.status}, expected Approved`,
      });
    }

    refund.status = "Executed";

    // Update payment status
    const payment = state.payments.get(refund.order_id);
    if (payment) {
      const totalRefunded = (payment.refunds || [])
        .filter((r) => r.status === "Executed")
        .reduce((sum, r) => sum + r.amount, 0);

      payment.status =
        totalRefunded >= payment.amount ? "FullyRefunded" : "PartiallyRefunded";
    }

    json(res, 200, { ok: true, refund_id });
  },

  "GET /mock/contract/get_refund": (req, res) => {
    const url = new URL(req.url, `http://localhost:${PORT}`);
    const refund_id = url.searchParams.get("refund_id");

    if (!refund_id) return badRequest(res, "refund_id query param required");

    const refund = state.refunds.get(refund_id);
    if (!refund) {
      return json(res, 404, {
        error: "ContractError",
        code: "RefundNotFound",
        message: `No refund found for refund_id: ${refund_id}`,
      });
    }

    json(res, 200, refund);
  },

  "GET /mock/contract/get_payment": (req, res) => {
    const url = new URL(req.url, `http://localhost:${PORT}`);
    const order_id = url.searchParams.get("order_id");

    if (!order_id) return badRequest(res, "order_id query param required");

    const payment = state.payments.get(order_id);
    if (!payment) {
      return json(res, 404, {
        error: "ContractError",
        code: "PaymentNotFound",
        message: `No payment found for order_id: ${order_id}`,
      });
    }

    json(res, 200, payment);
  },

  // ── Escrow simulation endpoints ─────────────────────────────────────────────

  "POST /mock/contract/create_escrow": async (req, res) => {
    const body = await readBody(req);
    const { escrow_id, payer, merchant, amount, unlock_at } = body;

    if (!escrow_id || !payer || !merchant || !amount) {
      return badRequest(res, "escrow_id, payer, merchant, amount required");
    }

    if (state.escrows.has(escrow_id)) {
      return json(res, 400, {
        error: "ContractError",
        code: "EscrowAlreadyExists",
        message: `Escrow already exists for escrow_id: ${escrow_id}`,
      });
    }

    const escrow = {
      escrow_id,
      payer,
      merchant,
      amount,
      unlock_at: unlock_at || 0,
      status: "Pending",
      funds_returned: false,
    };

    state.escrows.set(escrow_id, escrow);
    json(res, 200, { ok: true, escrow_id, status: escrow.status });
  },

  "POST /mock/contract/release_escrow": async (req, res) => {
    const body = await readBody(req);
    const { escrow_id, caller } = body;

    if (!escrow_id) return badRequest(res, "escrow_id required");

    const escrow = state.escrows.get(escrow_id);
    if (!escrow) {
      return json(res, 400, {
        error: "ContractError",
        code: "EscrowNotFound",
        message: `No escrow found for escrow_id: ${escrow_id}`,
      });
    }

    if (escrow.status !== "Pending") {
      return json(res, 400, {
        error: "ContractError",
        code: "InvalidEscrowState",
        message: `Escrow is in state ${escrow.status}, expected Pending`,
      });
    }

    escrow.status = "Released";
    escrow.funds_returned = false;
    escrow.released_by = caller || null;

    json(res, 200, { ok: true, escrow_id, status: escrow.status });
  },

  "POST /mock/contract/cancel_escrow": async (req, res) => {
    const body = await readBody(req);
    const { escrow_id, caller } = body;

    if (!escrow_id) return badRequest(res, "escrow_id required");

    const escrow = state.escrows.get(escrow_id);
    if (!escrow) {
      return json(res, 400, {
        error: "ContractError",
        code: "EscrowNotFound",
        message: `No escrow found for escrow_id: ${escrow_id}`,
      });
    }

    if (escrow.status !== "Pending") {
      return json(res, 400, {
        error: "ContractError",
        code: "InvalidEscrowState",
        message: `Escrow is in state ${escrow.status}, expected Pending`,
      });
    }

    const nowSeconds = Math.floor(Date.now() / 1000);
    if (nowSeconds >= escrow.unlock_at) {
      return json(res, 400, {
        error: "ContractError",
        code: "EscrowUnlockPassed",
        message: "Escrow can no longer be cancelled after unlock_at.",
      });
    }

    escrow.status = "Cancelled";
    escrow.funds_returned = true;
    escrow.cancelled_by = caller || null;

    json(res, 200, { ok: true, escrow_id, status: escrow.status, funds_returned: true });
  },

  "GET /mock/contract/get_escrow": (req, res) => {
    const url = new URL(req.url, `http://localhost:${PORT}`);
    const escrow_id = url.searchParams.get("escrow_id");

    if (!escrow_id) return badRequest(res, "escrow_id query param required");

    const escrow = state.escrows.get(escrow_id);
    if (!escrow) {
      return json(res, 404, {
        error: "ContractError",
        code: "EscrowNotFound",
        message: `No escrow found for escrow_id: ${escrow_id}`,
      });
    }

    json(res, 200, escrow);
  },

  // ── Admin endpoints (IP allowlisted) ────────────────────────────────────────

  "POST /mock/admin/pause_contract": async (req, res) => {
    const body = await readBody(req);
    state.contractPaused = true;
    json(res, 200, { ok: true, paused: true, reason: body.reason || null });
  },

  "POST /mock/admin/emergency_withdraw": async (req, res) => {
    const body = await readBody(req);
    json(res, 200, { ok: true, withdrawn: true, destination: body.destination || null });
  },

  "POST /mock/admin/suspend_merchant": async (req, res) => {
    const body = await readBody(req);
    if (!body.address) return badRequest(res, "address required");
    const merchant = state.merchants.get(body.address) || { address: body.address };
    merchant.suspended = true;
    state.merchants.set(body.address, merchant);
    json(res, 200, { ok: true, suspended: true, address: body.address });
  },
};

// ── Route introspection ───────────────────────────────────────────────────────

/**
 * Returns a stable, machine-readable list of implemented endpoints.
 *
 * Each entry is `{ method, path }` where `path` is the pathname without any
 * query string (e.g. `{ method: "GET", path: "/mock/contract/get_refund" }`).
 * The list is sorted so that contract tests and CI can diff it deterministically
 * against `docs/openapi.yaml`.
 *
 * @returns {{ method: string, path: string }[]}
 */
function listRoutes() {
  return Object.keys(routes)
    .map((key) => {
      const [method, path] = key.split(" ");
      return { method, path };
    })
    .sort((a, b) =>
      a.path === b.path
        ? a.method.localeCompare(b.method)
        : a.path.localeCompare(b.path)
    );
}

// ── Server ────────────────────────────────────────────────────────────────────

const server = http.createServer(async (req, res) => {
  // CORS preflight
  if (req.method === "OPTIONS") {
    res.writeHead(204, { "Access-Control-Allow-Origin": "*", "Access-Control-Allow-Methods": "GET,POST,DELETE,OPTIONS", "Access-Control-Allow-Headers": "Content-Type,Authorization" });
    return res.end();
  }

  // Strip query string for route matching
  const pathname = req.url.split("?")[0];

  // Admin routes are IP allowlisted; non-allowlisted callers get 403.
  if (pathname.startsWith("/admin") && !adminIpGuard(req, res)) {
    return;
  }

  const key = `${req.method} ${pathname}`;
  let handler = routes[key];

  // Support simple `:param` path segments (e.g. DELETE /admin/merchant-keys/:id)
  if (!handler) {
    const segments = pathname.split("/");
    for (const routeKey of Object.keys(routes)) {
      const [method, routePath] = routeKey.split(" ");
      if (method !== req.method) continue;
      const routeSegments = routePath.split("/");
      if (routeSegments.length !== segments.length) continue;
      const matches = routeSegments.every(
        (seg, i) => seg.startsWith(":") || seg === segments[i]
      );
      if (matches) {
        handler = routes[routeKey];
        break;
      }
    }
  }

  if (handler) {
    try {
      await handler(req, res);
    } catch (err) {
      console.error("Handler error:", err);
      json(res, 500, { error: "InternalError", message: String(err) });
    }
  } else {
    notFound(res);
  }
});

/**
 * Starts the mock server programmatically.
 *
 * @param {number} [port] Port to listen on (defaults to `PORT`).
 * @returns {Promise<import("http").Server>} Resolves once the server is listening.
 */
function start(port = PORT) {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, () => {
      server.removeListener("error", reject);
      console.log(`Mock contract server listening on http://localhost:${server.address().port}`);
      resolve(server);
    });
  });
}

/**
 * Stops the mock server.
 *
 * @returns {Promise<void>}
 */
function stop() {
  return new Promise((resolve, reject) => {
    if (!server.listening) return resolve();
    server.close((err) => (err ? reject(err) : resolve()));
  });
}

module.exports = {
  routes,
  listRoutes,
  start,
  stop,
  server,
  resetState,
  PORT,
};

// Only auto-start when executed directly (e.g. `node server.js`), not when
// required by the contract test or CI tooling.
if (require.main === module) {
  start();
}
