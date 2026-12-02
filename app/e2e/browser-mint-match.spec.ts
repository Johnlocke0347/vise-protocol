import { Connection, Keypair } from "@solana/web3.js";
import { expect, test } from "@playwright/test";
import devnetMarkets from "../src/data/devnet_markets.json";
import fallbackTelemetry from "../src/data/live_telemetry.json";

test("Fresh 0-SOL / 0-USDC wallet clicks faucet once (real faucet-authority SOL drip + 1,000 USDC), enforces >=1,000 guard, and executes live Atomic Mint-Match", async ({
  page,
  request,
}) => {
  // Completely fresh wallet: 0 Devnet SOL, 0 Devnet Test USDC (zero pre-funding!)
  const freshWallet = Keypair.generate();
  const secretKeyArr = Array.from(freshWallet.secretKey);

  const devnetRpc =
    process.env.DEVNET_RPC_URL?.trim() ||
    (process.env.HELIUS_API_KEY?.trim()
      ? `https://devnet.helius-rpc.com/?api-key=${process.env.HELIUS_API_KEY.trim()}`
      : "https://api.devnet.solana.com");
  const conn = new Connection(devnetRpc, "confirmed");

  // Confirm wallet genuinely starts at 0 lamports on Devnet
  expect(await conn.getBalance(freshWallet.publicKey, "confirmed")).toBe(0);

  const consoleErrors: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error") {
      consoleErrors.push(msg.text());
      console.error("[browser-console-error]", msg.text());
    }
  });
  page.on("pageerror", (err) => {
    consoleErrors.push(err.message);
    console.error("[browser-pageerror]", err.message);
  });

  // Inject WalletAdapter test signer (only active when built with NEXT_PUBLIC_DEVNET_BURNER=true)
  await page.addInitScript((sk) => {
    (window as any).__VISE_E2E_SECRET_KEY__ = sk;
  }, secretKeyArr);

  await page.goto("/");

  // 1. Wait for live on-chain Solvency Proof Panel & verify On-Chain Jump-Rate Curve panel
  await expect(page.locator("#solvency-all-pass")).toHaveText("ALL INVARIANTS EXACT", {
    timeout: 30_000,
  });
  await expect(page.locator("#rate-risk-curve-panel")).toContainText("Carry Regime & Jump-Curve Risk");
  await expect(page.locator("#rate-risk-curve-svg")).toBeVisible();
  await expect(page.locator("#rate-risk-curve-svg")).toContainText("KINK 80%");
  await expect(page.locator("#rate-risk-curve-svg")).toContainText("VISE EPOCH CAP CEILING");
  await expect(page.locator("#rate-risk-curve-svg")).toContainText("VISE FIXED STRIP");

  // Toggle Calm Regime 30d view and back to Jump-Rate Curve
  await page.locator("#chart-tab-calm-30d").click();
  await expect(page.locator("#rate-risk-curve-panel")).toContainText("Calm Regime Realized Carry");
  await page.locator("#chart-tab-jump-curve").click();
  await expect(page.locator("#rate-risk-curve-svg")).toContainText("KINK 80%");

  const setsBeforeStr = (await page.locator("#solvency-sets-outstanding").innerText()).trim();
  const vaultBeforeStr = (await page.locator("#solvency-settlement-vault").innerText()).trim();
  const setsBefore = Number(setsBeforeStr);
  const vaultBeforeUsd = Number(vaultBeforeStr.replace(/[^0-9.]/g, ""));
  console.log(`[browser-e2e] Pre-trade Solvency Panel -> sets=${setsBefore}, vault=${vaultBeforeStr}`);

  // 2. Connect fresh 0-SOL / 0-USDC wallet via official @solana/wallet-adapter-react-ui modal
  await page.getByRole("button", { name: /Select Wallet/i }).click();
  await page.getByRole("button", { name: /Vise Browser Wallet/i }).click();
  await expect(page.locator("#wallet-usdc-balance")).toHaveText("0.00", { timeout: 20_000 });

  // 0-SOL hint explains the faucet also sends Devnet SOL + Phantom Devnet switch steps
  const devnetHint = page.locator("#devnet-cluster-hint");
  await expect(devnetHint).toBeVisible({ timeout: 20_000 });
  await expect(devnetHint).toContainText("0.025 Devnet SOL");
  await expect(devnetHint).toContainText(
    "Switch Phantom to Devnet (Settings > Developer Settings > Testnet Mode)"
  );

  // 3. Click 1-Click Devnet Faucet ONCE -> single tx drips 0.025 SOL + mints 1,000 Test USDC
  const faucetBtn = page.locator("#btn-faucet-usdc");
  await expect(faucetBtn).toHaveText("Get 1,000 Test USDC (Devnet)");
  await faucetBtn.click();

  const txLink = page.locator("#last-tx-link");
  await expect(txLink).toBeVisible({ timeout: 35_000 });
  const faucetHref = await txLink.getAttribute("href");
  const faucetTxSig = faucetHref?.split("/tx/")[1]?.split("?")[0] ?? "";
  expect(faucetTxSig.length).toBeGreaterThan(40);
  await expect(page.locator("#tx-status-banner")).toContainText("+ 0.025 Devnet SOL");
  console.log(`[browser-e2e] Real Browser 1-Click Faucet (USDC + 0.025 SOL Drip) Tx: ${faucetTxSig}`);

  // Confirm wallet now holds 1,000.00 Test USDC in UI AND 0.025 SOL on-chain
  await expect(page.locator("#wallet-usdc-balance")).toHaveText("1,000.00", { timeout: 20_000 });
  const postDripLamports = await conn.getBalance(freshWallet.publicKey, "confirmed");
  expect(postDripLamports).toBeGreaterThanOrEqual(25_000_000);
  await expect(devnetHint).toBeHidden({ timeout: 15_000 });
  console.log(
    `[browser-e2e] Fresh wallet post-faucet balances -> ${(postDripLamports / 1e9).toFixed(4)} SOL, 1,000.00 Test USDC`
  );

  // 3b. Verify stateless >= 1,000 Test USDC balance guard against quoter wallet (HTTP 400)
  const guardRes = await request.post("/api/faucet-usdc", {
    data: { recipient: devnetMarkets.wallets.quoter },
  });
  expect(guardRes.status()).toBe(400);
  const guardBody = await guardRes.json();
  expect(String(guardBody?.error ?? "")).toContain(">= 1,000");
  console.log(`[browser-e2e] Stateless >= 1,000 faucet guard verified (HTTP 400): ${guardBody.error}`);

  // 4. Execute live Devnet Atomic Mint-Match (3 Rate Long contracts) using the freshly dripped SOL + USDC
  await page.locator("#input-order-qty").fill("3");
  await page.locator("#btn-autofill-best").click();
  await page.locator("#btn-submit-trade").click();

  await expect
    .poll(
      async () => {
        const href = await page.locator("#last-tx-link").getAttribute("href");
        return href?.split("/tx/")[1]?.split("?")[0] ?? "";
      },
      { timeout: 45_000 }
    )
    .not.toBe(faucetTxSig);

  const tradeHref = await page.locator("#last-tx-link").getAttribute("href");
  const tradeTxSig = tradeHref?.split("/tx/")[1]?.split("?")[0] ?? "";
  expect(tradeTxSig.length).toBeGreaterThan(40);
  console.log(`[browser-e2e] Real Browser Wallet Devnet Mint-Match Tx: ${tradeTxSig}`);

  // 5. Verify Live On-Chain Solvency Panel updated by exact +3 sets and +$4.500000 USDC
  await expect(page.locator("#solvency-sets-outstanding")).toHaveText(String(setsBefore + 3), {
    timeout: 20_000,
  });
  const vaultAfterStr = (await page.locator("#solvency-settlement-vault").innerText()).trim();
  const vaultAfterUsd = Number(vaultAfterStr.replace(/[^0-9.]/g, ""));
  expect(Math.abs(vaultAfterUsd - (vaultBeforeUsd + 4.5))).toBeLessThan(1e-6);
  await expect(page.locator("#solvency-all-pass")).toHaveText("ALL INVARIANTS EXACT");
  await expect(page.locator("#execution-tape-table")).toContainText("MINT-MATCH");

  console.log(
    `[browser-e2e] Post-trade Solvency Panel -> sets=${setsBefore + 3}, vault=${vaultAfterStr} (ALL INVARIANTS EXACT)`
  );

  // Zero console/page errors across entire browser session
  expect(consoleErrors).toEqual([]);

  const shotPath = process.env.VISE_SCREENSHOT_PATH;
  if (shotPath) {
    await page.screenshot({ path: shotPath, fullPage: true });
  }
});

test("UI displays visible STALE DATA badge on telemetry fallback and links faucet.solana.com when SOL drip is unavailable", async ({
  page,
}) => {
  const unfunded = Keypair.generate();
  await page.addInitScript((sk) => {
    (window as any).__VISE_E2E_SECRET_KEY__ = sk;
  }, Array.from(unfunded.secretKey));

  // Simulate mainnet telemetry fallback response
  await page.route("**/api/telemetry", async (route) => {
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        ...fallbackTelemetry,
        live: false,
        stale: true,
        staleReason: "Mainnet RPC unreachable — displaying cached Custody snapshot",
      }),
    });
  });

  // Simulate SOL drip unavailable (low authority reserve) response from faucet
  await page.route("**/api/faucet-usdc", async (route) => {
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        ok: true,
        signature: "1111111111111111111111111111111111111111111111111111111111111111",
        amountUi: 1000,
        usdcMint: devnetMarkets.collateral.usdcMint,
        solDrippedLamports: 0,
        solDrippedUi: 0,
        solDripStatus: "skipped_low_authority_balance",
        solDripNote:
          "Devnet SOL gas drip skipped (faucet authority below 0.5 SOL reserve); minted Test USDC only. Get Devnet SOL at https://faucet.solana.com.",
      }),
    });
  });

  await page.goto("/");

  // Verify visible STALE DATA badge with UTC timestamp
  const staleBadge = page.locator("#telemetry-stale-badge");
  await expect(staleBadge).toBeVisible({ timeout: 20_000 });
  await expect(staleBadge).toContainText("STALE DATA");
  await expect(staleBadge).toContainText("2026-12-01");

  // Connect unfunded wallet and verify 0-SOL hint + fallback faucet.solana.com link when drip is unavailable
  await page.getByRole("button", { name: /Select Wallet/i }).click();
  await page.getByRole("button", { name: /Vise Browser Wallet/i }).click();
  const devnetHint = page.locator("#devnet-cluster-hint");
  await expect(devnetHint).toBeVisible({ timeout: 20_000 });
  await expect(devnetHint).toContainText("0.025 Devnet SOL");
  await expect(devnetHint).toContainText(
    "Switch Phantom to Devnet (Settings > Developer Settings > Testnet Mode)"
  );

  await page.locator("#btn-faucet-usdc").click();
  await expect(devnetHint).toContainText("below 0.5 SOL reserve");
  await expect(devnetHint.locator('a[href="https://faucet.solana.com"]')).toBeVisible();
});
