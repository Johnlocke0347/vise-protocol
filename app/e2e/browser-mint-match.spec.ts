import * as fs from "fs";
import * as path from "path";
import { expect, test } from "@playwright/test";

test("Browser wallet executes a real devnet Atomic Mint-Match and Live Solvency Panel updates", async ({
  page,
}) => {
  const kpPath = path.resolve(__dirname, "..", "..", "keypairs", "deployer.json");
  const secretKeyArr: number[] = JSON.parse(fs.readFileSync(kpPath, "utf-8"));

  // Inject WalletAdapter test signer into headless Chromium window prior to page boot
  await page.addInitScript((sk) => {
    (window as any).__VISE_E2E_SECRET_KEY__ = sk;
  }, secretKeyArr);

  page.on("console", (msg) => {
    if (msg.type() === "error") console.error("[browser-console-error]", msg.text());
  });
  page.on("pageerror", (err) => console.error("[browser-pageerror]", err.message));

  await page.goto("/");

  // 1. Wait for initial live on-chain Solvency Proof Panel load on Flagship 7d SOL-collateral longs
  await expect(page.locator("#solvency-all-pass")).toHaveText("ALL INVARIANTS EXACT", {
    timeout: 30_000,
  });

  const setsBeforeStr = (await page.locator("#solvency-sets-outstanding").innerText()).trim();
  const vaultBeforeStr = (await page.locator("#solvency-settlement-vault").innerText()).trim();
  const setsBefore = Number(setsBeforeStr);
  const vaultBeforeUsd = Number(vaultBeforeStr.replace(/[^0-9.]/g, ""));
  console.log(`[browser-e2e] Pre-trade Solvency Panel -> sets=${setsBefore}, vault=${vaultBeforeStr}`);

  // 2. Connect browser wallet via official @solana/wallet-adapter-react-ui modal
  await page.getByRole("button", { name: /Select Wallet/i }).click();
  await page.getByRole("button", { name: /Vise Browser Wallet/i }).click();

  // Wait for wallet USDC balance to populate (> 0)
  await expect(page.locator("#wallet-usdc-balance")).not.toHaveText("0.00", {
    timeout: 20_000,
  });

  // 3. Fill 3 Rate Long contracts crossing resting Bootstrap BuyShort ask (Atomic Mint-Match!)
  await page.locator("#input-order-qty").fill("3");
  await page.locator("#btn-autofill-best").click();
  await page.locator("#btn-submit-trade").click();

  // 4. Wait for real Solana devnet confirmation banner & tx link
  const txLink = page.locator("#last-tx-link");
  await expect(txLink).toBeVisible({ timeout: 45_000 });
  const href = await txLink.getAttribute("href");
  const txSig = href?.split("/tx/")[1]?.split("?")[0] ?? "";
  expect(txSig.length).toBeGreaterThan(40);
  console.log(`[browser-e2e] Real Browser Wallet Devnet Mint-Match Tx: ${txSig}`);

  // 5. Verify Live On-Chain Solvency Panel updated by exact +3 sets and +$4.500000 USDC (3 * R_max=$1.50)
  await expect(page.locator("#solvency-sets-outstanding")).toHaveText(String(setsBefore + 3), {
    timeout: 20_000,
  });
  const vaultAfterStr = (await page.locator("#solvency-settlement-vault").innerText()).trim();
  const vaultAfterUsd = Number(vaultAfterStr.replace(/[^0-9.]/g, ""));
  expect(Math.abs(vaultAfterUsd - (vaultBeforeUsd + 4.5))).toBeLessThan(1e-6);
  await expect(page.locator("#solvency-all-pass")).toHaveText("ALL INVARIANTS EXACT");

  // Verify Unified Book Execution Tape displays MINT-MATCH badge
  await expect(page.locator("#execution-tape-table")).toContainText("MINT-MATCH");

  console.log(
    `[browser-e2e] Post-trade Solvency Panel -> sets=${setsBefore + 3}, vault=${vaultAfterStr} (ALL INVARIANTS EXACT)`
  );

  // Capture screenshot artifact for visual verification
  const shotPath = process.env.VISE_SCREENSHOT_PATH;
  if (shotPath) {
    await page.screenshot({ path: shotPath, fullPage: true });
  }
});
