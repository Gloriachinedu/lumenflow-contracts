import express, { Express, Request, Response, NextFunction } from 'express';
import crypto from 'crypto';
import { Client as LumenFlowClient } from '@lumenflow/sdk';

export interface ShopifyAppConfig {
  /** Shopify API key (client id) */
  apiKey: string;
  /** Shopify API secret */
  apiSecret: string;
  /** Shopify app scopes */
  scopes: string[];
  /** Public URL where the app is hosted */
  hostName: string;
  /** LumenFlow API base URL */
  lumenflowBaseUrl?: string;
  /** Optional LumenFlow API key used as fallback when no per-merchant key is stored */
  lumenflowApiKey?: string;
  /** Port to listen on when started directly */
  port?: number;
}

export interface MerchantSession {
  shop: string;
  accessToken: string;
  scope: string;
  lumenflowApiKey?: string;
  installedAt: string;
}

export interface SessionStore {
  get(shop: string): Promise<MerchantSession | undefined>;
  set(shop: string, session: MerchantSession): Promise<void>;
  delete(shop: string): Promise<void>;
}

export class InMemorySessionStore implements SessionStore {
  private sessions = new Map<string, MerchantSession>();

  async get(shop: string): Promise<MerchantSession | undefined> {
    return this.sessions.get(shop);
  }

  async set(shop: string, session: MerchantSession): Promise<void> {
    this.sessions.set(shop, session);
  }

  async delete(shop: string): Promise<void> {
    this.sessions.delete(shop);
  }
}

export interface ShopifyApp {
  app: Express;
  sessionStore: SessionStore;
  getLumenFlowClient(shop: string): Promise<LumenFlowClient>;
}

const SHOP_DOMAIN_REGEX = /^[a-zA-Z0-9][a-zA-Z0-9-]*\.myshopify\.com$/;

function isValidShop(shop: unknown): shop is string {
  return typeof shop === 'string' && SHOP_DOMAIN_REGEX.test(shop);
}

function verifyHmac(query: Record<string, unknown>, secret: string): boolean {
  const { hmac, signature, ...rest } = query;
  if (typeof hmac !== 'string') {
    return false;
  }
  const message = Object.keys(rest)
    .sort()
    .map((key) => {
      const value = rest[key];
      const serialized = Array.isArray(value) ? value.join(',') : String(value);
      return `${key}=${serialized}`;
    })
    .join('&');
  const digest = crypto.createHmac('sha256', secret).update(message).digest('hex');
  const a = Buffer.from(digest, 'utf8');
  const b = Buffer.from(hmac, 'utf8');
  if (a.length !== b.length) {
    return false;
  }
  return crypto.timingSafeEqual(a, b);
}

function verifyWebhookHmac(rawBody: Buffer, hmacHeader: string | undefined, secret: string): boolean {
  if (!hmacHeader) {
    return false;
  }
  const digest = crypto.createHmac('sha256', secret).update(rawBody).digest('base64');
  const a = Buffer.from(digest, 'utf8');
  const b = Buffer.from(hmacHeader, 'utf8');
  if (a.length !== b.length) {
    return false;
  }
  return crypto.timingSafeEqual(a, b);
}

function generateNonce(): string {
  return crypto.randomBytes(16).toString('hex');
}

export function createShopifyApp(config: ShopifyAppConfig, sessionStore?: SessionStore): ShopifyApp {
  if (!config.apiKey || !config.apiSecret) {
    throw new Error('Shopify apiKey and apiSecret are required');
  }

  const store: SessionStore = sessionStore ?? new InMemorySessionStore();
  const app = express();

  // Keep raw body for webhook signature verification
  app.use(
    express.json({
      verify: (req: any, _res, buf) => {
        req.rawBody = buf;
      },
    }),
  );

  const nonceStore = new Map<string, { shop: string; createdAt: number }>();

  // Health check
  app.get('/health', (_req: Request, res: Response) => {
    res.status(200).json({ status: 'ok' });
  });

  // OAuth install route
  app.get('/auth/install', (req: Request, res: Response) => {
    const shop = req.query.shop;
    if (!isValidShop(shop)) {
      res.status(400).send('Missing or invalid shop parameter');
      return;
    }

    const nonce = generateNonce();
    nonceStore.set(nonce, { shop, createdAt: Date.now() });

    const redirectUri = `${config.hostName.replace(/\/$/, '')}/auth/callback`;
    const params = new URLSearchParams({
      client_id: config.apiKey,
      scope: config.scopes.join(','),
      redirect_uri: redirectUri,
      state: nonce,
    });

    res.redirect(`https://${shop}/admin/oauth/authorize?${params.toString()}`);
  });

  // OAuth callback route
  app.get('/auth/callback', async (req: Request, res: Response) => {
    const { shop, code, state } = req.query;

    if (!isValidShop(shop)) {
      res.status(400).send('Missing or invalid shop parameter');
      return;
    }
    if (typeof code !== 'string' || typeof state !== 'string') {
      res.status(400).send('Missing code or state parameter');
      return;
    }

    const nonceEntry = nonceStore.get(state);
    if (!nonceEntry || nonceEntry.shop !== shop) {
      res.status(403).send('Invalid OAuth state');
      return;
    }
    nonceStore.delete(state);

    try {
      const tokenResponse = await fetch(`https://${shop}/admin/oauth/access_token`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          client_id: config.apiKey,
          client_secret: config.apiSecret,
          code,
        }),
      });

      if (!tokenResponse.ok) {
        res.status(502).send('Failed to exchange authorization code for access token');
        return;
      }

      const tokenData = (await tokenResponse.json()) as {
        access_token: string;
        scope: string;
      };

      const existing = await store.get(shop);
      const session: MerchantSession = {
        shop,
        accessToken: tokenData.access_token,
        scope: tokenData.scope,
        lumenflowApiKey: existing?.lumenflowApiKey ?? config.lumenflowApiKey,
        installedAt: existing?.installedAt ?? new Date().toISOString(),
      };
      await store.set(shop, session);

      res.redirect(`https://${shop}/admin/apps`);
    } catch (err) {
      console.error('OAuth callback error', err);
      res.status(500).send('OAuth callback failed');
    }
  });

  // Middleware to authenticate merchant requests via session
  const requireMerchantSession = async (req: Request, res: Response, next: NextFunction) => {
    const shop = (req.query.shop as string) || (req.headers['x-shopify-shop-domain'] as string);
    if (!isValidShop(shop)) {
      res.status(401).json({ error: 'Missing or invalid shop' });
      return;
    }
    const session = await store.get(shop);
    if (!session) {
      res.status(401).json({ error: 'Shop is not installed' });
      return;
    }
    (req as any).merchantSession = session;
    next();
  };

  // Configure the merchant's LumenFlow API key
  app.post('/api/config/lumenflow-key', requireMerchantSession, async (req: Request, res: Response) => {
    const session = (req as any).merchantSession as MerchantSession;
    const { apiKey } = req.body ?? {};
    if (typeof apiKey !== 'string' || apiKey.length === 0) {
      res.status(400).json({ error: 'apiKey is required' });
      return;
    }
    await store.set(session.shop, { ...session, lumenflowApiKey: apiKey });
    res.status(200).json({ status: 'configured' });
  });

  // Payment extension routes
  app.get('/api/payments/methods', requireMerchantSession, async (req: Request, res: Response) => {
    try {
      const session = (req as any).merchantSession as MerchantSession;
      const client = buildClient(session);
      const methods = await client.payments.listMethods();
      res.status(200).json({ methods });
    } catch (err) {
      console.error('Failed to list payment methods', err);
      res.status(502).json({ error: 'Failed to list payment methods' });
    }
  });

  app.post('/api/payments/intents', requireMerchantSession, async (req: Request, res: Response) => {
    try {
      const session = (req as any).merchantSession as MerchantSession;
      const { amount, currency, orderId, metadata } = req.body ?? {};
      if (typeof amount !== 'number' || typeof currency !== 'string') {
        res.status(400).json({ error: 'amount and currency are required' });
        return;
      }
      const client = buildClient(session);
      const intent = await client.payments.createIntent({
        amount,
        currency,
        orderId,
        metadata,
      });
      res.status(201).json({ intent });
    } catch (err) {
      console.error('Failed to create payment intent', err);
      res.status(502).json({ error: 'Failed to create payment intent' });
    }
  });

  app.get('/api/payments/intents/:id', requireMerchantSession, async (req: Request, res: Response) => {
    try {
      const session = (req as any).merchantSession as MerchantSession;
      const client = buildClient(session);
      const intent = await client.payments.getIntent(req.params.id);
      res.status(200).json({ intent });
    } catch (err) {
      console.error('Failed to fetch payment intent', err);
      res.status(502).json({ error: 'Failed to fetch payment intent' });
    }
  });

  // LumenFlow webhook handler: updates Shopify order on payment confirmation
  app.post('/webhooks/lumenflow', async (req: Request, res: Response) => {
    const rawBody: Buffer | undefined = (req as any).rawBody;
    const signature = req.headers['x-lumenflow-signature'] as string | undefined;

    if (!rawBody || !verifyWebhookHmac(rawBody, signature, config.apiSecret)) {
      res.status(401).json({ error: 'Invalid webhook signature' });
      return;
    }

    const event = req.body as {
      type?: string;
      data?: {
        intentId?: string;
        orderId?: string;
        shop?: string;
        status?: string;
      };
    };

    if (event.type !== 'payment.confirmed' || !event.data?.orderId || !event.data?.shop) {
      res.status(200).json({ status: 'ignored' });
      return;
    }

    const { shop, orderId, intentId } = event.data;
    if (!isValidShop(shop)) {
      res.status(400).json({ error: 'Invalid shop in webhook payload' });
      return;
    }

    const session = await store.get(shop);
    if (!session) {
      res.status(404).json({ error: 'Shop session not found' });
      return;
    }

    try {
      const orderGid = orderId.startsWith('gid://')
        ? orderId
        : `gid://shopify/Order/${orderId}`;

      const mutation = `
        mutation MarkOrderPaid($input: OrderMarkAsPaidInput!) {
          orderMarkAsPaid(input: $input) {
            order { id displayFinancialStatus }
            userErrors { field message }
          }
        }
      `;

      const response = await fetch(`https://${shop}/admin/api/2024-07/graphql.json`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'X-Shopify-Access-Token': session.accessToken,
        },
        body: JSON.stringify({
          query: mutation,
          variables: { input: { id: orderGid } },
        }),
      });

      if (!response.ok) {
        res.status(502).json({ error: 'Failed to update Shopify order' });
        return;
      }

      const result = (await response.json()) as {
        data?: { orderMarkAsPaid?: { userErrors?: Array<{ message: string }> } };
      };
      const userErrors = result.data?.orderMarkAsPaid?.userErrors ?? [];
      if (userErrors.length > 0) {
        console.error('Shopify order update errors', userErrors);
        res.status(422).json({ error: 'Shopify rejected order update', details: userErrors });
        return;
      }

      res.status(200).json({ status: 'processed', orderId, intentId });
    } catch (err) {
      console.error('Webhook processing error', err);
      res.status(500).json({ error: 'Webhook processing failed' });
    }
  });

  // Shopify mandatory GDPR webhooks
  app.post('/webhooks/shopify/customers-data-request', (req: Request, res: Response) => {
    res.status(200).json({ received: true });
  });

  app.post('/webhooks/shopify/customers-redact', async (req: Request, res: Response) => {
    const shop = req.body?.shop_domain;
    if (isValidShop(shop)) {
      await store.delete(shop);
    }
    res.status(200).json({ received: true });
  });

  app.post('/webhooks/shopify/shop-redact', async (req: Request, res: Response) => {
    const shop = req.body?.shop_domain;
    if (isValidShop(shop)) {
      await store.delete(shop);
    }
    res.status(200).json({ received: true });
  });

  function buildClient(session: MerchantSession): LumenFlowClient {
    const apiKey = session.lumenflowApiKey ?? config.lumenflowApiKey;
    if (!apiKey) {
      throw new Error('No LumenFlow API key configured for this merchant');
    }
    return new LumenFlowClient({
      apiKey,
      baseUrl: config.lumenflowBaseUrl,
    });
  }

  async function getLumenFlowClient(shop: string): Promise<LumenFlowClient> {
    const session = await store.get(shop);
    if (!session) {
      throw new Error(`No session found for shop ${shop}`);
    }
    return buildClient(session);
  }

  return { app, sessionStore: store, getLumenFlowClient };
}

function loadConfigFromEnv(): ShopifyAppConfig {
  const apiKey = process.env.SHOPIFY_API_KEY;
  const apiSecret = process.env.SHOPIFY_API_SECRET;
  const hostName = process.env.SHOPIFY_APP_URL;
  if (!apiKey || !apiSecret || !hostName) {
    throw new Error('SHOPIFY_API_KEY, SHOPIFY_API_SECRET and SHOPIFY_APP_URL must be set');
  }
  return {
    apiKey,
    apiSecret,
    hostName,
    scopes: (process.env.SHOPIFY_SCOPES ?? 'read_orders,write_orders').split(','),
    lumenflowBaseUrl: process.env.LUMENFLOW_BASE_URL,
    lumenflowApiKey: process.env.LUMENFLOW_API_KEY,
    port: process.env.PORT ? Number(process.env.PORT) : 3000,
  };
}

if (require.main === module) {
  const config = loadConfigFromEnv();
  const { app } = createShopifyApp(config);
  const port = config.port ?? 3000;
  app.listen(port, () => {
    console.log(`Shopify LumenFlow app listening on port ${port}`);
  });
}

export default createShopifyApp;