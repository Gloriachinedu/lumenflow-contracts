'use strict';

const request = require('supertest');
const express = require('express');

const securityHeaders = require('./securityHeaders');

const REQUIRED_HEADERS = {
  'x-content-type-options': 'nosniff',
  'x-frame-options': 'DENY',
  'referrer-policy': 'same-origin',
  'strict-transport-security': 'max-age=31536000; includeSubDomains',
};

function assertSecurityHeaders(res) {
  for (const [name, expected] of Object.entries(REQUIRED_HEADERS)) {
    expect(res.headers[name]).toBe(expected);
  }
  expect(res.headers['permissions-policy']).toBeDefined();
  expect(typeof res.headers['permissions-policy']).toBe('string');
  expect(res.headers['permissions-policy'].length).toBeGreaterThan(0);
}

describe('Security headers integration', () => {
  let app;

  beforeAll(() => {
    app = express();
    app.use(securityHeaders());

    // Public / health routes
    app.get('/health', (req, res) => res.status(200).json({ status: 'ok' }));
    app.get('/status', (req, res) => res.status(200).json({ status: 'running' }));

    // Authenticated route (simulated auth middleware)
    const requireAuth = (req, res, next) => {
      if (req.headers.authorization !== 'Bearer test-token') {
        return res.status(401).json({ error: 'Unauthorized' });
      }
      return next();
    };

    app.get('/api/webhooks', requireAuth, (req, res) =>
      res.status(200).json({ webhooks: [] })
    );

    app.post('/api/webhooks', requireAuth, (req, res) =>
      res.status(201).json({ id: 'wh_1' })
    );

    // Error responses
    app.get('/api/error', (req, res) => res.status(500).json({ error: 'Internal error' }));
    app.get('/api/not-found', (req, res) => res.status(404).json({ error: 'Not found' }));

    // 404 fallback
    app.use((req, res) => res.status(404).json({ error: 'Not found' }));
  });

  describe('public routes', () => {
    it('applies security headers to /health', async () => {
      const res = await request(app).get('/health');
      expect(res.status).toBe(200);
      assertSecurityHeaders(res);
    });

    it('applies security headers to /status', async () => {
      const res = await request(app).get('/status');
      expect(res.status).toBe(200);
      assertSecurityHeaders(res);
    });
  });

  describe('authenticated routes', () => {
    it('applies security headers and succeeds on GET /api/webhooks with valid auth', async () => {
      const res = await request(app)
        .get('/api/webhooks')
        .set('Authorization', 'Bearer test-token');
      expect(res.status).toBe(200);
      expect(res.body).toEqual({ webhooks: [] });
      assertSecurityHeaders(res);
    });

    it('applies security headers and succeeds on POST /api/webhooks with valid auth', async () => {
      const res = await request(app)
        .post('/api/webhooks')
        .set('Authorization', 'Bearer test-token');
      expect(res.status).toBe(201);
      expect(res.body).toEqual({ id: 'wh_1' });
      assertSecurityHeaders(res);
    });

    it('applies security headers on 401 unauthorized response', async () => {
      const res = await request(app).get('/api/webhooks');
      expect(res.status).toBe(401);
      assertSecurityHeaders(res);
    });
  });

  describe('error responses', () => {
    it('applies security headers on 500 error', async () => {
      const res = await request(app).get('/api/error');
      expect(res.status).toBe(500);
      assertSecurityHeaders(res);
    });

    it('applies security headers on 404 error', async () => {
      const res = await request(app).get('/api/not-found');
      expect(res.status).toBe(404);
      assertSecurityHeaders(res);
    });

    it('applies security headers on unmatched route (fallback 404)', async () => {
      const res = await request(app).get('/does-not-exist');
      expect(res.status).toBe(404);
      assertSecurityHeaders(res);
    });
  });
});