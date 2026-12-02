import * as fs from "fs";
import * as path from "path";
import { expect, test } from "@playwright/test";

test("Browser wallet verifies Jump-Rate Curve, executes 1-Click Devnet Faucet + real Atomic Mint-Match, and Solvency Panel updates", async ({
  page,
}) => {
  const kpPath = path.resolve(__dirname, "..", "..", "keypairs", "deployer.json");
  const secretKeyArr: number[] = JSON.parse(fs.readFileSync(kpPath, "utf-8"));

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

  // 2. Connect browser wallet via official @solana/wallet-adapter-react-ui modal
  await page.getByRole("button", { name: /Select Wallet/i }).click();
  await page.getByRole("button", { name: /Vise Browser Wallet/i }).click();

  await expect(page.locator("#wallet-usdc-balance")).not.toHaveText("0.00", {
    timeout: 20_000,
  });
  const usdcBeforeText = (await page.locator("#wallet-usdc-balance").innerText()).trim();
  const usdcBefore = Number(usdcBeforeText.replace(/,/g, ""));

  // 3. Test 1-Click Devnet Test USDC Faucet button (/api/faucet-usdc)
  const faucetBtn = page.locator("#btn-faucet-usdc");
  await expect(faucetBtn).toHaveText("Get 1,000 Test USDC (Devnet)");
  await faucetBtn.click();

  const txLink = page.locator("#last-tx-link");
  await expect(txLink).toBeVisible({ timeout: 35_000 });
  const faucetHref = await txLink.getAttribute("href");
  const faucetTxSig = faucetHref?.split("/tx/")[1]?.split("?")[0] ?? "";
  expect(faucetTxSig.length).toBeGreaterThan(40);
  console.log(`[browser-e2e] Real Browser 1-Click Faucet Devnet Tx: ${faucetTxSig}`);

  // Verify USDC balance increased by +1,000.00
  await expect
    .poll(
      async () =>
        Number(((await page.locator("#wallet-usdc-balance").innerText()) || "0").replace(/,/g, "")),
      { timeout: 20_000 }
    )
    .toBeCloseTo(usdcBefore + 1000, 1);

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
