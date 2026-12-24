/**
 * idempotency-store.js
 *
 * Pluggable idempotency store for webhook event delivery.
 *
 * The default implementation is an in-memory store suitable for
 * development and testing.  For production, swap it with the
 * RedisIdempotencyStore or implement the IdempotencyStore interface
 * backed by any persistent database.
 *
 * Interface contract
 * ------------------
 * Every store implementation must expose:
 *   async has(token: string): Promise<boolean>
 *   async add(token: string, meta?: object): Promise<void>
 *   async get(token: string): Promise<object|null>   // stored record, if any
 *   async size(): Promise<number>          // optional, for observability
 *   async filterUnseen(tokens: string[]): Promise<string[]>
 *       // returns the subset of tokens not yet recorded as delivered,
 *       // preserving input order (used by event replay deduplication)
 *
 * Usage
 * -----
 *   const { MemoryIdempotencyStore } = require('./idempotency-store');
 *   const store = new MemoryIdempotencyStore();
 *   if (await store.has(pagingToken)) return; // already processed
 *   await store.add(pagingToken, { processedAt: new Date() });
 */

'use strict';

// ---------------------------------------------------------------------------
// In-memory store (development / testing)
// ---------------------------------------------------------------------------

class MemoryIdempotencyStore {
  constructor() {
    /** @type {Map<string, { processedAt: Date, meta: object }>} */
    this._records = new Map();
  }

  /**
   * Returns true if the token has already been processed.
   * @param {string} token
   * @returns {Promise<boolean>}
   */
  async has(token) {
    return this._records.has(token);
  }

  /**
   * Records a token as processed.
   * @param {string} token
   * @param {object} [meta={}]
   * @returns {Promise<void>}
   */
  async add(token, meta = {}) {
    this._records.set(token, { processedAt: new Date(), meta });
  }

  /**
   * Returns the stored record for a token, or null if not present.
   * @param {string} token
   * @returns {Promise<object|null>}
   */
  async get(token) {
    return this._records.get(token) || null;
  }

  /**
   * Returns the number of stored tokens.
   * @returns {Promise<number>}
   */
  async size() {
    return this._records.size;
  }

  /**
   * Returns the subset of tokens that have not yet been recorded as
   * delivered, preserving the order of the input array.
   * @param {string[]} tokens
   * @returns {Promise<string[]>}
   */
  async filterUnseen(tokens) {
    if (!Array.isArray(tokens)) return [];
    return tokens.filter((token) => !this._records.has(token));
  }
}

// ---------------------------------------------------------------------------
// Redis store (production-grade, requires 'ioredis' peer dependency)
// ---------------------------------------------------------------------------

/**
 * A Redis-backed idempotency store.
 *
 * Tokens are stored as Redis keys with an optional TTL so that the
 * store does not grow without bound in long-running deployments.
 *
 * The stored value is a JSON record containing the original response
 * payload (if any) so that duplicate submissions within the TTL window
 * can be answered with the original response instead of an error.
 *
 * @example
 *   const Redis = require('ioredis');
 *   const { RedisIdempotencyStore } = require('./idempotency-store');
 *   const store = new RedisIdempotencyStore(new Redis(), { ttlSeconds: 86400 * 7 });
 */
class RedisIdempotencyStore {
  /**
   * @param {object} redisClient  An ioredis (or compatible) client instance.
   * @param {object} [options]
   * @param {string} [options.keyPrefix='lumenflow:webhook:seen:']
   * @param {number} [options.ttlSeconds=604800]  Default: 7 days.
   */
  constructor(redisClient, options = {}) {
    this._redis = redisClient;
    this._prefix = options.keyPrefix || 'lumenflow:webhook:seen:';
    this._ttl = options.ttlSeconds !== undefined ? options.ttlSeconds : 60 * 60 * 24 * 7;
  }

  /** @param {string} token */
  _key(token) {
    return `${this._prefix}${token}`;
  }

  /**
   * Returns true if the token has already been processed.
   * @param {string} token
   * @returns {Promise<boolean>}
   */
  async has(token) {
    const result = await this._redis.exists(this._key(token));
    return result === 1;
  }

  /**
   * Records a token as processed (atomic SET NX with TTL).
   *
   * The `meta` object may include a `response` property holding the
   * original response payload; it is persisted alongside the record so
   * that duplicates can be answered with the original response.
   *
   * @param {string} token
   * @param {object} [meta={}]
   * @returns {Promise<void>}
   */
  async add(token, meta = {}) {
    const value = JSON.stringify({ processedAt: new Date().toISOString(), meta });
    if (this._ttl > 0) {
      await this._redis.set(this._key(token), value, 'EX', this._ttl, 'NX');
    } else {
      await this._redis.setnx(this._key(token), value);
    }
  }

  /**
   * Returns the stored record for a token, or null if not present
   * (e.g. after the TTL window has expired).
   * @param {string} token
   * @returns {Promise<object|null>}
   */
  async get(token) {
    const raw = await this._redis.get(this._key(token));
    if (raw === null || raw === undefined) return null;
    try {
      return JSON.parse(raw);
    } catch (_err) {
      // Corrupt / non-JSON value: treat as a seen flag without payload.
      return { processedAt: null, meta: {} };
    }
  }

  /**
   * Returns the approximate count of stored tokens matching the prefix.
   * @returns {Promise<number>}
   */
  async size() {
    const keys = await this._redis.keys(`${this._prefix}*`);
    return keys.length;
  }

  /**
   * Returns the subset of tokens that have not yet been recorded as
   * delivered, preserving the order of the input array.
   *
   * Uses a single pipelined EXISTS per token so the round-trip cost is
   * one network call regardless of batch size.
   *
   * @param {string[]} tokens
   * @returns {Promise<string[]>}
   */
  async filterUnseen(tokens) {
    if (!Array.isArray(tokens) || tokens.length === 0) return [];
    const pipeline = this._redis.pipeline();
    for (const token of tokens) {
      pipeline.exists(this._key(token));
    }
    const results = await pipeline.exec();
    const unseen = [];
    for (let i = 0; i < tokens.length; i++) {
      const entry = results[i];
      // ioredis pipeline entries are [err, result]; tolerate plain values too.
      const exists = Array.isArray(entry) ? entry[1] : entry;
      if (exists !== 1) unseen.push(tokens[i]);
    }
    return unseen;
  }
}

module.exports = { MemoryIdempotencyStore, RedisIdempotencyStore };
