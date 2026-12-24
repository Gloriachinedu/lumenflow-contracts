# Contributor Onboarding Video Script

This short script is designed for a 3–5 minute contributor walkthrough of the LumenFlow repository.

## Suggested structure

1. Opening hook (0:00–0:20)
   - Introduce the repository and its purpose: a Soroban smart-contract payment platform for Stellar.
   - Mention that the goal of the walkthrough is to help a new contributor get from clone to first PR safely.

2. Repository tour (0:20–1:10)
   - Point contributors to the main contract implementation in [contracts/lumenflow/src/lib.rs](../contracts/lumenflow/src/lib.rs).
   - Highlight supporting modules such as [contracts/lumenflow/src/test.rs](../contracts/lumenflow/src/test.rs), [contracts/lumenflow/src/storage.rs](../contracts/lumenflow/src/storage.rs), and [contracts/lumenflow/src/error.rs](../contracts/lumenflow/src/error.rs).
   - Mention the docs folder and the developer guide in [docs/ONBOARDING.md](./ONBOARDING.md).

3. Setup and verification (1:10–2:00)
   - Show the required tools: Rust, Stellar CLI, Docker, and Git.
   - Mention the WASM target command: `rustup target add wasm32-unknown-unknown`.
   - Run a quick verification command such as `cargo test --all-features`.

4. Local workflow (2:00–3:00)
   - Explain how to run the local network helper script in [scripts/local_up.sh](../scripts/local_up.sh).
   - Mention that the local deployment flow is documented in [docs/ONBOARDING.md](./ONBOARDING.md).
   - Note that contributors should keep the contract auth model in mind, because Soroban calls are signed transactions rather than bearer-token requests.

5. Contribution workflow (3:00–4:00)
   - Encourage contributors to create a feature branch from the upstream repository.
   - Remind them to keep changes focused, add or update tests, and verify them before opening a PR.
   - Mention the importance of linking the PR to the relevant issue and following the repository’s contribution guidance in [CONTRIBUTING.md](../CONTRIBUTING.md).

## Sample narration

"Welcome to LumenFlow. In this short walkthrough, I’ll show you how the repository is organized, how to run the test suite locally, and how to prepare your first contribution. The contract entrypoints live in the main contract module, while the test suite and storage helpers live alongside them. After installing the prerequisites and adding the WASM target, you can build and run the tests with cargo. If you want to test against a local network, the repository includes a local startup script and the onboarding guide walks through the step-by-step flow. When you are ready to contribute, open a focused branch, verify your changes, and submit a PR that references the related issue."

---

# WooCommerce Merchant Onboarding Video Script

This 4–6 minute script is for WooCommerce merchants integrating LumenFlow into their store. It complements the WooCommerce section of [docs/ecommerce-integration.md](./ecommerce-integration.md).

## Suggested structure

1. Opening hook (0:00–0:25)
   - Introduce LumenFlow as a Soroban smart-contract payment platform for Stellar.
   - State the goal: accept payments in a WooCommerce store in a few minutes, with no custom code.

2. Plugin installation (0:25–1:30)
   - Show the WooCommerce plugin package and where to obtain it.
   - Walk through uploading and activating the plugin in the WordPress admin under **Plugins → Add New**.
   - Confirm the LumenFlow payment gateway appears under **WooCommerce → Settings → Payments**.

3. API key configuration (1:30–2:45)
   - Open **WooCommerce → Settings → Payments → LumenFlow**.
   - Enable the gateway and paste the merchant API key and API secret issued for the store.
   - Point out that keys are stored server-side and should never be committed to a repository or shared in screenshots.
   - Save the settings and confirm the gateway shows as enabled.

4. Test checkout (2:45–4:00)
   - Add a product to the cart and proceed to checkout using the LumenFlow gateway.
   - Complete a payment against the Stellar test network and show the confirmation screen.
   - Verify the order status updates in **WooCommerce → Orders** and that the transaction hash is recorded on the order.

5. Webhook verification (4:00–5:15)
   - Show the webhook endpoint URL configured for the store.
   - Trigger a test event and confirm the delivery succeeds in the webhook logs.
   - Explain that webhook signatures are verified by the plugin, and that failed deliveries should be retried from the WooCommerce status page.

6. Wrap-up (5:15–5:45)
   - Recap: install the plugin, configure API keys, run a test checkout, and verify webhooks.
   - Point merchants to [docs/ecommerce-integration.md](./ecommerce-integration.md) for the written guide and troubleshooting steps.

## Sample narration

"Welcome to LumenFlow. In this short walkthrough, I’ll show you how to add LumenFlow payments to your WooCommerce store. First, install and activate the LumenFlow plugin from the WordPress admin, then open the WooCommerce payment settings and enter the API key and secret for your store. With the gateway enabled, run a test checkout on the Stellar test network and confirm the order appears with its transaction hash. Finally, check that the webhook endpoint is receiving events and that signatures verify correctly. For the full written guide, see the WooCommerce section of the ecommerce integration documentation."

## Transcript

A transcript of the recorded video should be added alongside the video link in [docs/ecommerce-integration.md](./ecommerce-integration.md) so the walkthrough is accessible to merchants who cannot watch the video.
