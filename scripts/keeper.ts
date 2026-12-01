import * as fs from "fs";
import * as path from "path";
import {
  Connection,
  Keypair,
  PublicKey,
  SYSVAR_CLOCK_PUBKEY,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import { createConnection, loadKeypair, withRetry } from "./rpc";
import { getPrograms } from "./vise-sdk";

export async function readOnChainUnixTimestamp(conn: Connection): Promise<number> {
  const info = await withRetry("getAccountInfo(SYSVAR_CLOCK)", () =>
    conn.getAccountInfo(SYSVAR_CLOCK_PUBKEY, "confirmed")
  );
  if (!info?.data || info.data.length < 40) {
    return Math.floor(Date.now() / 1000);
  }
  return Number(Buffer.from(info.data).readBigInt64LE(32));
}

export interface KeeperSettlementReport {
  market: string;
  settler: string;
  txSignature: string;
  epochEnd: number;
  settledAt: number;
  settlementDriftSecs: number;
  settlementLagSecs: number;
  lateSettled: boolean;
  payoutLongMicroUsdc: number;
  payoutShortMicroUsdc: number;
  keeperBountyPaidLamports: number;
  creatorBountyRefundedLamports: number;
  statusNote: string;
}

/**
 * Waits until on-chain cluster clock reaches `market.epoch_end` (if within `maxWaitSecs`) and
 * executes permissionless `settle()` signed by `keeper` (`Ffdw2vYKWZCezq12X4MekxsXxzXVXu6Zveequw6nbUAH`).
 */
export async function settleMarketWhenDue(
  conn: Connection,
  keeper: Keypair,
  marketPubkey: PublicKey,
  maxWaitSecs = 120
): Promise<KeeperSettlementReport> {
  const { vise } = getPrograms(conn, keeper);
  let marketAcc = await withRetry("fetch(RateMarket)", () =>
    vise.account.rateMarket.fetch(marketPubkey)
  );
  if (marketAcc.status === 2) {
    throw new Error(`Market ${marketPubkey.toBase58()} is already settled`);
  }

  const epochEnd = Number(marketAcc.epochEnd.toString());
  const deadlineMs = Date.now() + maxWaitSecs * 1000;

  while (true) {
    const chainTime = await readOnChainUnixTimestamp(conn);
    const remaining = epochEnd - chainTime;
    if (remaining <= 0) {
      break;
    }
    if (Date.now() > deadlineMs) {
      throw new Error(
        `Market ${marketPubkey.toBase58()} still ${remaining}s from expiry (exceeds maxWaitSecs=${maxWaitSecs})`
      );
    }
    console.log(
      `[keeper] Waiting ${remaining}s for epoch_end=${epochEnd} (chainTime=${chainTime})...`
    );
    await new Promise((r) => setTimeout(r, Math.min(2000, Math.max(500, remaining * 500))));
  }

  // Submit settle() with retry in case validator blockTime leads Clock sysvar by 1 slot
  const settleIx = await vise.methods
    .settle()
    .accountsStrict({
      settler: keeper.publicKey,
      market: marketPubkey,
      custody: marketAcc.custody,
      creator: marketAcc.creator,
    })
    .instruction();

  const sig = await withRetry(
    "keeperSettle",
    async () => {
      const tx = new Transaction().add(settleIx);
      return await sendAndConfirmTransaction(conn, tx, [keeper]);
    },
    10,
    1000
  );

  marketAcc = await withRetry("fetchSettledMarket", () =>
    vise.account.rateMarket.fetch(marketPubkey)
  );

  const drift = Number(marketAcc.settlementDriftSecs.toString());
  const late = marketAcc.lateSettled === 1;
  const report: KeeperSettlementReport = {
    market: marketPubkey.toBase58(),
    settler: keeper.publicKey.toBase58(),
    txSignature: sig,
    epochEnd,
    settledAt: Number(marketAcc.settledAt.toString()),
    settlementDriftSecs: drift,
    settlementLagSecs: Number(marketAcc.settlementLagSecs.toString()),
    lateSettled: late,
    payoutLongMicroUsdc: Number(marketAcc.payoutLong.toString()),
    payoutShortMicroUsdc: Number(marketAcc.payoutShort.toString()),
    keeperBountyPaidLamports: Number(marketAcc.keeperBountyPaid.toString()),
    creatorBountyRefundedLamports: Number(marketAcc.creatorBountyRefunded.toString()),
    statusNote: late
      ? `Late settled at epoch end within recorded drift (${drift}s > max_drift_secs)`
      : `Settled at epoch end within recorded drift (${drift}s)`,
  };

  console.log(
    `[keeper] ${report.statusNote} | Long=${(report.payoutLongMicroUsdc / 1e6).toFixed(
      6
    )} USDC | Short=${(report.payoutShortMicroUsdc / 1e6).toFixed(
      6
    )} USDC | BountyPaid=${report.keeperBountyPaidLamports} lamports | Tx=${sig}`
  );
  return report;
}

async function main() {
  const conn = createConnection("devnet");
  const keeper = loadKeypair("keeper");
  const mIdx = process.argv.indexOf("--market");

  if (mIdx >= 0 && process.argv[mIdx + 1]) {
    await settleMarketWhenDue(conn, keeper, new PublicKey(process.argv[mIdx + 1]), 180);
    return;
  }

  const manifestPath = path.resolve(__dirname, "..", "data", "devnet_markets.json");
  if (!fs.existsSync(manifestPath)) {
    throw new Error("Pass --market <PUBKEY> or create data/devnet_markets.json first");
  }
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf-8"));
  const { vise } = getPrograms(conn, keeper);
  const nowSec = Math.floor(Date.now() / 1000);

  for (const [key, entry] of Object.entries<any>(manifest.markets ?? {})) {
    const pk = new PublicKey(entry.market);
    const m = await vise.account.rateMarket.fetch(pk);
    const end = Number(m.epochEnd.toString());
    if (m.status === 1 && end <= nowSec + 90) {
      console.log(`[keeper] Settling due market ${key} (${pk.toBase58()})...`);
      await settleMarketWhenDue(conn, keeper, pk, 120);
    } else {
      console.log(
        `[keeper] Market ${key} (${pk.toBase58()}): status=${m.status}, expiresIn=${end - nowSec}s`
      );
    }
  }
}

if (require.main === module) {
  main()
    .then(() => process.exit(0))
    .catch((err) => {
      console.error(err);
      process.exit(1);
    });
}
