/**
 * Records the Vise live Devnet demo with Playwright (real UI, real Devnet txs).
 * Usage: DRY=1 tsx scripts/record-demo.ts   (no video, validates flow)
 *        tsx scripts/record-demo.ts          (records to demo/raw)
 * Env: DEVNET_RPC_URL, BASE_URL (default http://localhost:3100)
 * A fresh throwaway burner wallet is generated and funded with 0.05 SOL from keypairs/deployer.json
 * (setup only, not shown in the video). The faucet itself is clicked in the real UI.
 */
import * as fs from "fs";
import * as path from "path";
import { chromium, Page, Locator } from "playwright";
import { Connection, Keypair, SystemProgram, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";

const ROOT = path.resolve(__dirname, "..");
const DEMO = path.join(ROOT, "demo");
const BASE = process.env.BASE_URL || "http://localhost:3100";
const DRY = process.env.DRY === "1";
const RPC = process.env.DEVNET_RPC_URL || "https://api.devnet.solana.com";
fs.mkdirSync(path.join(DEMO, "raw"), { recursive: true });
fs.mkdirSync(path.join(DEMO, "debug"), { recursive: true });

const timings: { label: string; ms: number }[] = [];
const txs: Record<string, string> = {};
let t0 = Date.now();
const mark = (label: string) => {
  timings.push({ label, ms: Date.now() - t0 });
  console.log(`[t=${Date.now() - t0}] ${label}`);
};
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

const OVERLAY = `
(() => {
  if (window.__viseOverlay) return; window.__viseOverlay = true;
  const css = document.createElement('style');
  css.textContent = \`
  #__cur{position:fixed;left:0;top:0;width:22px;height:22px;margin:-11px 0 0 -11px;border-radius:50%;background:rgba(0,229,176,.85);border:2px solid #fff;box-shadow:0 0 12px rgba(0,229,176,.9);z-index:2147483647;pointer-events:none;transition:transform .05s}
  .__rip{position:fixed;width:20px;height:20px;margin:-10px 0 0 -10px;border-radius:50%;border:3px solid #00e5b0;z-index:2147483646;pointer-events:none;animation:__rip .7s ease-out forwards}
  @keyframes __rip{to{transform:scale(4);opacity:0}}
  .__hl{outline:3px solid #00e5b0 !important;outline-offset:4px;border-radius:6px;animation:__pulse 1.1s ease-in-out infinite}
  @keyframes __pulse{0%,100%{box-shadow:0 0 0 0 rgba(0,229,176,.55)}50%{box-shadow:0 0 0 14px rgba(0,229,176,0)}}\`;
  document.documentElement.appendChild(css);
  const cur = document.createElement('div'); cur.id='__cur';
  const add = () => { if(!cur.isConnected) document.documentElement.appendChild(cur); };
  add(); new MutationObserver(add).observe(document.documentElement,{childList:true});
  window.addEventListener('mousemove', e => { cur.style.left=e.clientX+'px'; cur.style.top=e.clientY+'px'; }, true);
  window.addEventListener('mousedown', e => { const r=document.createElement('div'); r.className='__rip'; r.style.left=e.clientX+'px'; r.style.top=e.clientY+'px'; document.documentElement.appendChild(r); setTimeout(()=>r.remove(),800); }, true);
  window.__hl = (el, ms) => { if(!el) return; el.classList.add('__hl'); setTimeout(()=>el.classList.remove('__hl'), ms); };
})();`;

async function failShot(page: Page | undefined, name: string, reason: string): Promise<never> {
  try {
    if (page) await page.screenshot({ path: path.join(DEMO, "debug", `${name}.png`) });
  } catch {}
  console.error(`FAIL[${name}]: ${reason.slice(0, 200)}`);
  process.exit(1);
}

async function step<T>(page: Page, name: string, fn: () => Promise<T>): Promise<T> {
  try {
    return await fn();
  } catch (e1) {
    console.warn(`retry ${name}: ${String((e1 as Error).message).slice(0, 120)}`);
    await sleep(1500);
    try {
      return await fn();
    } catch (e2) {
      return failShot(page, name, String((e2 as Error).message));
    }
  }
}

async function moveTo(page: Page, loc: Locator) {
  await loc.scrollIntoViewIfNeeded();
  const b = await loc.boundingBox();
  if (!b) throw new Error("no bbox");
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 30 });
}
async function click(page: Page, loc: Locator) {
  await moveTo(page, loc);
  await sleep(350);
  await loc.click();
}
async function hl(loc: Locator, ms: number) {
  await loc.first().evaluate((el, m) => (window as any).__hl(el, m), ms);
  await sleep(ms);
}
const parseNum = (s: string) => parseFloat(s.replace(/[^0-9.]/g, ""));
const sigOf = (href: string | null) => href?.split("/tx/")[1]?.split("?")[0] ?? "";

async function main() {
  const deployer = Keypair.fromSecretKey(
    Uint8Array.from(JSON.parse(fs.readFileSync(path.join(ROOT, "keypairs", "deployer.json"), "utf-8")))
  );
  const conn = new Connection(RPC, "confirmed");
  const burner = Keypair.generate();
  await sendAndConfirmTransaction(
    conn,
    new Transaction().add(
      SystemProgram.transfer({ fromPubkey: deployer.publicKey, toPubkey: burner.publicKey, lamports: 50_000_000 })
    ),
    [deployer]
  );
  console.log("burner funded (setup)");

  const browser = await chromium.launch({ args: ["--force-device-scale-factor=1"] });
  const ctx = await browser.newContext({
    viewport: { width: 1920, height: 1080 },
    deviceScaleFactor: 1,
    ...(DRY ? {} : { recordVideo: { dir: path.join(DEMO, "raw"), size: { width: 1920, height: 1080 } } }),
  });
  t0 = Date.now();
  await ctx.addInitScript(OVERLAY);
  await ctx.addInitScript((sk) => ((window as any).__VISE_E2E_SECRET_KEY__ = sk), Array.from(burner.secretKey));
  const page = await ctx.newPage();
  const videoPages: { name: string; page: Page }[] = [{ name: "main", page }];
  page.setDefaultTimeout(90_000);

  try {
    // ---------------- Scene 1 ----------------
    mark("scene1_start");
    await page.goto(BASE, { waitUntil: "domcontentloaded" });
    await step(page, "s1-load", async () => {
      await page.locator("#solvency-all-pass").waitFor({ timeout: 60_000 });
      await page.getByText("14d Flagship").first().waitFor({ timeout: 30_000 });
    });
    mark("terminal_loaded");
    await page.mouse.move(600, 300, { steps: 25 });
    await sleep(2500);
    await step(page, "s1-tab14d", async () => hl(page.getByText("14d Flagship").first(), 2200));
    await step(page, "s1-curve", async () => {
      const svg = page.locator("#rate-risk-curve-svg");
      await svg.scrollIntoViewIfNeeded();
      await svg.waitFor();
      await moveTo(page, svg);
      mark("curve_visible");
      await hl(svg, 2200);
      const kink = page.locator("#rate-risk-curve-svg").getByText(/KINK 80%/).first();
      await moveTo(page, kink);
      mark("kink_highlight");
      await hl(kink, 2500);
    });
    await step(page, "s1-calm", async () => {
      await click(page, page.locator("#chart-tab-calm-30d"));
      await page.locator("#rate-risk-curve-panel").getByText(/Calm Regime/).first().waitFor();
      mark("calm30d_visible");
      await sleep(2800);
      await click(page, page.locator("#chart-tab-jump-curve"));
      await page.locator("#rate-risk-curve-svg").getByText(/KINK 80%/).first().waitFor();
      await sleep(1500);
    });
    mark("scene1_end");

    // ---------------- Scene 2 ----------------
    mark("scene2_start");
    await page.evaluate(() => window.scrollTo({ top: 0, behavior: "smooth" }));
    await sleep(1200);
    await step(page, "s2-connect", async () => {
      await click(page, page.getByRole("button", { name: /Select Wallet/i }));
      await click(page, page.getByRole("button", { name: /Vise Browser Wallet/i }));
      await page.locator("#wallet-usdc-balance").waitFor({ timeout: 30_000 });
    });
    mark("wallet_connected");
    await sleep(1500);

    const faucetBtn = page.locator("#btn-faucet-usdc");
    await step(page, "s2-faucet", async () => {
      await click(page, faucetBtn);
      mark("faucet_clicked");
      await page.locator("#last-tx-link").waitFor({ state: "visible", timeout: 90_000 });
      txs.faucet = sigOf(await page.locator("#last-tx-link").getAttribute("href"));
      if (txs.faucet.length < 40) throw new Error("faucet sig missing");
      mark("faucet_tx_shown");
      await page.locator("#wallet-usdc-balance").getByText("1,000.00").waitFor({ timeout: 90_000 });
      mark("balance_confirmed");
      await hl(page.locator("#wallet-usdc-balance"), 2500);
    });
    fs.writeFileSync(path.join(DEMO, "txs.json"), JSON.stringify(txs, null, 2));

    const setsBefore = parseNum(await page.locator("#solvency-sets-outstanding").innerText());
    const vaultBefore = Math.round(parseNum(await page.locator("#solvency-settlement-vault").innerText()) * 1e6);
    mark(`solvency_before sets=${setsBefore} vault=${vaultBefore}`);

    await step(page, "s2-order", async () => {
      const qty = page.locator("#input-order-qty");
      await click(page, qty);
      await qty.fill("2");
      await click(page, page.locator("#btn-autofill-best"));
      await sleep(1500);
      const submit = page.locator("#btn-submit-trade");
      await hl(submit, 1500);
      await click(page, submit);
      mark("order_submitted");
      await page.waitForFunction(
        (prev) => {
          const a = document.querySelector("#last-tx-link")?.getAttribute("href") || "";
          return a.includes("/tx/") && !a.includes(prev);
        },
        txs.faucet,
        { timeout: 90_000 }
      );
      txs.mint_match = sigOf(await page.locator("#last-tx-link").getAttribute("href"));
      mark("tx_confirmed");
    });
    fs.writeFileSync(path.join(DEMO, "txs.json"), JSON.stringify(txs, null, 2));

    await step(page, "s2-tape", async () => {
      const tape = page.locator("#execution-tape-table");
      await tape.getByText("MINT-MATCH").first().waitFor({ timeout: 60_000 });
      mark("mint_match_badge_visible");
      await moveTo(page, tape.getByText("MINT-MATCH").first());
      await hl(tape.getByText("MINT-MATCH").first(), 2000);
      await page.locator("#solvency-sets-outstanding").scrollIntoViewIfNeeded();
      let setsAfter = NaN;
      let vaultAfter = NaN;
      for (let i = 0; i < 30; i++) {
        setsAfter = parseNum(await page.locator("#solvency-sets-outstanding").innerText());
        vaultAfter = Math.round(parseNum(await page.locator("#solvency-settlement-vault").innerText()) * 1e6);
        if (setsAfter === setsBefore + 2 && vaultAfter === vaultBefore + 6_000_000) break;
        await sleep(1000);
      }
      mark(`solvency_ticking sets=${setsAfter} vault_micro=${vaultAfter}`);
      if (setsAfter !== setsBefore + 2) throw new Error(`sets delta mismatch: ${setsBefore} -> ${setsAfter}`);
      if (vaultAfter !== vaultBefore + 6_000_000) throw new Error(`vault delta mismatch: ${vaultBefore} -> ${vaultAfter}`);
      await hl(page.locator("#solvency-all-pass"), 4000);
    });

    // Explorer proof (new page, same recorded context)
    try {
      const ex = await ctx.newPage();
      videoPages.push({ name: "explorer", page: ex });
      mark("explorer_open");
      await ex.goto(`https://explorer.solana.com/tx/${txs.mint_match}?cluster=devnet`, { timeout: 20_000 });
      await ex.getByText(/Success/i).first().waitFor({ timeout: 20_000 });
      mark("explorer_success_visible");
      await sleep(6000);
      mark("explorer_done");
      await ex.close();
    } catch (e) {
      mark("explorer_skipped");
      console.warn("explorer skipped");
    }
    await page.bringToFront();
    mark("scene2_end");

    // ---------------- Scene 3 ----------------
    mark("scene3_start");
    await page.evaluate(() => window.scrollTo({ top: 0, behavior: "smooth" }));
    await sleep(1000);
    await step(page, "s3-usdc", async () => {
      await click(page, page.locator("#market-tab-usdcShorts7d"));
      await page.getByText("$0.60 (60 bps)").first().waitFor({ timeout: 45_000 });
      mark("usdc_market_visible");
      await hl(page.getByText("$0.60 (60 bps)").first(), 2500);
      const jr = page.getByText(/15\.0%/).first();
      await jr.waitFor({ timeout: 30_000 });
      await moveTo(page, jr);
      mark("jump_ceiling_visible");
      await hl(jr, 2500);
      await sleep(1500);
    });
    await step(page, "s3-settled", async () => {
      await click(page, page.locator("#market-tab-fastDemoSol"));
      await page.getByText(/SETTLED/).first().waitFor({ timeout: 45_000 });
      mark("settled_demo_visible");
      await hl(page.getByText(/SETTLED/).first(), 2500);
      await page.waitForFunction(
        () => /0\.000000/.test(document.querySelector("#solvency-settlement-vault")?.textContent || ""),
        undefined,
        { timeout: 45_000 }
      );
      mark("zero_drain_visible");
      await hl(page.locator("#solvency-settlement-vault"), 2500);
    });
    mark("scene3_end");
  } finally {
    fs.writeFileSync(path.join(DEMO, "timings.json"), JSON.stringify(timings, null, 2));
    const vids: Record<string, string> = {};
    await ctx.close(); // finalizes video files
    if (!DRY) {
      for (const v of videoPages) {
        try {
          vids[v.name] = path.basename(await v.page.video()!.path());
        } catch {}
      }
      fs.writeFileSync(path.join(DEMO, "raw_videos.json"), JSON.stringify(vids, null, 2));
    }
    await browser.close();
  }
  console.log("DONE", JSON.stringify(txs));
}

main().catch((e) => {
  console.error("FAIL[main]:", String(e?.message ?? e).slice(0, 200));
  process.exit(1);
});
