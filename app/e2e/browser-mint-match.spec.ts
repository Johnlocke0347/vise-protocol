import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair, SystemProgram, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import { expect, test } from "@playwright/test";
import devnetMarkets from "../src/data/devnet_markets.json";
import fallbackTelemetry from "../src/data/live_telemetry.json";

function loadKeypairFromPath(kpPath: string): Keypair {
  const raw = JSON.parse(fs.readFileSync(kpPath, "utf-8"));
  return Keypair.fromSecretKey(Uint8Array.from(raw));
}

function resolveSolFunderKeypair(): Keypair {
  const repoRoot = path.resolve(__dirname, "..", "..");
  const candidates = [
    process.env.E2E_SOL_FUNDER_KEYPAIR_PATH,
    process.env.MINT_AUTHORITY_KEYPAIR_PATH,
    path.resolve(repoRoot, "keypairs", "faucet-authority.json"),
    path.resolve(repoRoot, "keypairs", "keeper.json"),
  ].filter((p): p is string => Boolean(p && p.trim().length > 0));

  for (const c of candidates) {
    const abs = path.isAbsolute(c) ? c : path.resolve(repoRoot, c);
    if (path.basename(abs) === "deployer.json") continue;
    if (fs.existsSync(abs)) {
      return loadKeypairFromPath(abs);
    }
  }
  throw new Error(
    "No non-deployer SOL funder keypair found for E2E (expected keypairs/faucet-authority.json or keypairs/keeper.json)"
  );
}

test("Browser wallet verifies Jump-Rate Curve, 1-Click Devnet Faucet + stateless >=1,000 guard, real Atomic Mint-Match, and Solvency Panel updates", async ({
  page,
  request,
}) => {
  // Fresh ephemeral browser wallet with 0 Test USDC (mirrors a real judge connecting Phantom)
  const ephemeralWallet = Keypair.generate();
  const secretKeyArr = Array.from(ephemeralWallet.secretKey);

  // Fund ephemeral wallet with 0.025 Devnet SOL for tx fees & Token-2022 ATA rent (never touches deployer.json)
  const devnetRpc =
    process.env.DEVNET_RPC_URL?.trim() ||
    (process.env.HELIUS_API_KEY?.trim()
      ? `https://devnet.helius-rpc.com/?api-key=${process.env.HELIUS_API_KEY.trim()}`
      : "https://api.devnet.solana.com");
  const conn = new Connection(devnetRpc, "confirmed");
  const funder = resolveSolFunderKeypair();
  const fundTx = new Transaction().add(
    SystemProgram.transfer({
      fromPubkey: funder.publicKey,
      toPubkey: ephemeralWallet.publicKey,
      lamports: 25_000_000, // 0.025 SOL
    })
  );
  await sendAndConfirmTransaction(conn, fundTx, [funder]);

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

  // 2. Connect fresh 0-USDC browser wallet via official @solana/wallet-adapter-react-ui modal
  await page.getByRole("button", { name: /Select Wallet/i }).click();
  await page.getByRole("button", { name: /Vise Browser Wallet/i }).click();
  await expect(page.locator("#wallet-usdc-balance")).toHaveText("0.00", { timeout: 20_000 });

  // 3. Test 1-Click Devnet Test USDC Faucet button (/api/faucet-usdc) from 0.00 -> 1,000.00
  const faucetBtn = page.locator("#btn-faucet-usdc");
  await expect(faucetBtn).toHaveText("Get 1,000 Test USDC (Devnet)");
  await faucetBtn.click();

  const txLink = page.locator("#last-tx-link");
  await expect(txLink).toBeVisible({ timeout: 35_000 });
  const faucetHref = await txLink.getAttribute("href");
  const faucetTxSig = faucetHref?.split("/tx/")[1]?.split("?")[0] ?? "";
  expect(faucetTxSig.length).toBeGreaterThan(40);
  console.log(`[browser-e2e] Real Browser 1-Click Faucet Devnet Tx: ${faucetTxSig}`);

  await expect(page.locator("#wallet-usdc-balance")).toHaveText("1,000.00", { timeout: 20_000 });

  // 3b. Verify stateless >= 1,000 Test USDC balance guard against a wallet holding >= 1,000 Test USDC
  //     (uses bootstrap quoter pubkey which is NOT in the 60s cooldown map, proving on-chain stateless refusal)
  const guardRes = await request.post("/api/faucet-usdc", {
    data: { recipient: devnetMarkets.wallets.quoter },
  });
  expect(guardRes.status()).toBe(400);
  const guardBody = await guardRes.json();
  expect(String(guardBody?.error ?? "")).toContain(">= 1,000");
  console.log(`[browser-e2e] Stateless >= 1,000 faucet guard verified (HTTP 400): ${guardBody.error}`);

  // 4. Execute live Devnet Atomic Mint-Match (3 Rate Long contracts crossing resting Bootstrap BuyShort ask)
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

test("UI displays visible STALE DATA badge with timestamp on telemetry fallback and Phantom Devnet hint when wallet has 0 Devnet SOL", async ({
  page,
}) => {
  // Fresh unfunded wallet (0 Devnet SOL -> triggers Phantom Devnet cluster hint)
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

  await page.goto("/");

  // Verify visible STALE DATA badge with UTC timestamp
  const staleBadge = page.locator("#telemetry-stale-badge");
  await expect(staleBadge).toBeVisible({ timeout: 20_000 });
  await expect(staleBadge).toContainText("STALE DATA");
  await expect(staleBadge).toContainText("2026-12-01");

  // Connect unfunded wallet and verify Phantom Devnet switch hint
  await page.getByRole("button", { name: /Select Wallet/i }).click();
  await page.getByRole("button", { name: /Vise Browser Wallet/i }).click();
  const devnetHint = page.locator("#devnet-cluster-hint");
  await expect(devnetHint).toBeVisible({ timeout: 20_000 });
  await expect(devnetHint).toContainText(
    "Switch Phantom to Devnet (Settings > Developer Settings > Testnet Mode)"
  );
});
