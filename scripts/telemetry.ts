import * as fs from "fs";
import * as path from "path";
import * as anchor from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, SystemProgram, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import { createConnection, loadKeypair, withRetry } from "./rpc";
import {
  HOURS_IN_YEAR,
  RATE_POWER,
  SOL_CUSTODY,
  USDC_CUSTODY,
  computeHourlyBorrowRate,
  extrapolateCumulativeRate,
  parseCustodyBytes,
} from "./verify-and-cache-mainnet";
import { deriveMirrorPda, encodeU128LeBytes, getPrograms } from "./vise-sdk";

export interface CustodyTelemetry {
  marketScopeLabel: string;
  custody: string;
  assetsOwned: string;
  assetsLocked: string;
  activeDebt: string;
  utilizationPct: number;
  hourlyBorrowRateScaled: string;
  hourlyBorrowPct: number;
  annualizedBorrowAprPct: number;
  cumulativeInterestRate: string;
  extrapolatedCumulativeRateNow: string;
  lastUpdate: number;
  freshnessLagSecs: number;
}

export async function fetchMainnetCustodyTelemetry(): Promise<{
  fetchedAtUnix: number;
  solCustodyBytes: Buffer;
  usdcCustodyBytes: Buffer;
  sol: CustodyTelemetry;
  usdc: CustodyTelemetry;
}> {
  const mainnet = createConnection("mainnet-beta");
  const nowSec = Math.floor(Date.now() / 1000);

  const [solInfo, usdcInfo] = await withRetry("getMultipleAccountsInfo(mainnetCustodies)", () =>
    mainnet.getMultipleAccountsInfo([SOL_CUSTODY, USDC_CUSTODY], "confirmed")
  );
  if (!solInfo?.data || !usdcInfo?.data) {
    throw new Error("Failed to fetch live mainnet SOL/USDC Custody accounts");
  }

  const solBuf = Buffer.from(solInfo.data);
  const usdcBuf = Buffer.from(usdcInfo.data);

  const formatEntry = (
    scopeLabel: string,
    pubkey: PublicKey,
    buf: Buffer
  ): CustodyTelemetry => {
    const parsed = parseCustodyBytes(buf);
    const { hourlyRate, utilRate } = computeHourlyBorrowRate(parsed);
    const extrap = extrapolateCumulativeRate(parsed, BigInt(nowSec));
    const utilPct = (Number(utilRate) / Number(RATE_POWER)) * 100;
    const hourlyPct = (Number(hourlyRate) / Number(RATE_POWER)) * 100;
    const aprPct = hourlyPct * Number(HOURS_IN_YEAR);
    return {
      marketScopeLabel: scopeLabel,
      custody: pubkey.toBase58(),
      assetsOwned: parsed.owned.toString(),
      assetsLocked: parsed.locked.toString(),
      activeDebt: parsed.debt.toString(),
      utilizationPct: Number(utilPct.toFixed(4)),
      hourlyBorrowRateScaled: hourlyRate.toString(),
      hourlyBorrowPct: Number(hourlyPct.toFixed(6)),
      annualizedBorrowAprPct: Number(aprPct.toFixed(4)),
      cumulativeInterestRate: parsed.cumulativeInterestRate.toString(),
      extrapolatedCumulativeRateNow: extrap.toString(),
      lastUpdate: Number(parsed.lastUpdate),
      freshnessLagSecs: Math.max(0, nowSec - Number(parsed.lastUpdate)),
    };
  };

  const sol = formatEntry("SOL-collateral longs", SOL_CUSTODY, solBuf);
  const usdc = formatEntry("USDC-collateral shorts", USDC_CUSTODY, usdcBuf);

  const outPath = path.resolve(__dirname, "..", "data", "live_telemetry.json");
  fs.writeFileSync(
    outPath,
    JSON.stringify(
      {
        fetchedAtUnix: nowSec,
        fetchedAtIso: new Date(nowSec * 1000).toISOString(),
        source: "solana-mainnet-beta (PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu)",
        custodies: { sol, usdc },
      },
      null,
      2
    )
  );

  return {
    fetchedAtUnix: nowSec,
    solCustodyBytes: solBuf,
    usdcCustodyBytes: usdcBuf,
    sol,
    usdc,
  };
}

/**
 * Initializes (if missing) or syncs a devnet `vise-custody-mirror` PDA with exact live mainnet Custody bytes.
 * Uploads 1117 serialized bytes in two packet-safe chunks (`0..600` and `600..1117`).
 */
export async function syncDevnetCustodyMirror(
  devnet: Connection,
  authority: Keypair,
  canonicalCustody: PublicKey,
  mainnetBytes: Buffer
): Promise<{ mirrorPda: PublicKey; txSignatures: string[] }> {
  const { mirror } = getPrograms(devnet, authority);
  const mirrorPda = deriveMirrorPda(authority.publicKey, canonicalCustody);
  const existing = await withRetry("getAccountInfo(mirrorPda)", () =>
    devnet.getAccountInfo(mirrorPda, "confirmed")
  );

  const sigs: string[] = [];
  if (!existing) {
    const initIx = await mirror.methods
      .initializeMirror(canonicalCustody)
      .accountsStrict({
        authority: authority.publicKey,
        mirror: mirrorPda,
        systemProgram: SystemProgram.programId,
      })
      .instruction();
    const chunk1Ix = await mirror.methods
      .writeCustodyBytes(0, Buffer.from(mainnetBytes.subarray(0, 600)))
      .accountsStrict({
        authority: authority.publicKey,
        mirror: mirrorPda,
      })
      .instruction();

    const tx1 = new Transaction().add(initIx, chunk1Ix);
    const sig1 = await withRetry("mirrorInitAndChunk1", () =>
      sendAndConfirmTransaction(devnet, tx1, [authority])
    );
    sigs.push(sig1);

    const chunk2Ix = await mirror.methods
      .writeCustodyBytes(600, Buffer.from(mainnetBytes.subarray(600, 1117)))
      .accountsStrict({
        authority: authority.publicKey,
        mirror: mirrorPda,
      })
      .instruction();
    const tx2 = new Transaction().add(chunk2Ix);
    const sig2 = await withRetry("mirrorChunk2", () =>
      sendAndConfirmTransaction(devnet, tx2, [authority])
    );
    sigs.push(sig2);
  } else {
    const parsed = parseCustodyBytes(mainnetBytes);
    const updIx = await mirror.methods
      .updateRateState(
        encodeU128LeBytes(parsed.cumulativeInterestRate),
        new anchor.BN(parsed.lastUpdate.toString()),
        new anchor.BN(parsed.owned.toString()),
        new anchor.BN(parsed.locked.toString())
      )
      .accountsStrict({
        authority: authority.publicKey,
        mirror: mirrorPda,
      })
      .instruction();
    const tx = new Transaction().add(updIx);
    const sig = await withRetry("mirrorUpdateRateState", () =>
      sendAndConfirmTransaction(devnet, tx, [authority])
    );
    sigs.push(sig);
  }

  return { mirrorPda, txSignatures: sigs };
}

async function main() {
  const syncDevnet = process.argv.includes("--sync-devnet");
  const watch = process.argv.includes("--watch");

  const runOnce = async () => {
    const t = await fetchMainnetCustodyTelemetry();
    console.log(
      `[telemetry ${new Date(t.fetchedAtUnix * 1000).toISOString()}] ` +
        `SOL-collateral longs: APR=${t.sol.annualizedBorrowAprPct.toFixed(2)}% | Util=${t.sol.utilizationPct.toFixed(2)}% | cumRate=${t.sol.cumulativeInterestRate} (lag ${t.sol.freshnessLagSecs}s) || ` +
        `USDC-collateral shorts: APR=${t.usdc.annualizedBorrowAprPct.toFixed(2)}% | Util=${t.usdc.utilizationPct.toFixed(2)}% | cumRate=${t.usdc.cumulativeInterestRate} (lag ${t.usdc.freshnessLagSecs}s)`
    );

    if (syncDevnet) {
      const devnet = createConnection("devnet");
      const deployer = loadKeypair("deployer");
      const rSol = await syncDevnetCustodyMirror(
        devnet,
        deployer,
        SOL_CUSTODY,
        t.solCustodyBytes
      );
      const rUsdc = await syncDevnetCustodyMirror(
        devnet,
        deployer,
        USDC_CUSTODY,
        t.usdcCustodyBytes
      );
      console.log(
        `[telemetry -> devnet mirror synced] SOL mirror=${rSol.mirrorPda.toBase58()} (${rSol.txSignatures.join(", ")}) | USDC mirror=${rUsdc.mirrorPda.toBase58()} (${rUsdc.txSignatures.join(", ")})`
      );
    }
  };

  await runOnce();
  if (watch) {
    setInterval(() => {
      runOnce().catch((e) => console.error("[telemetry] poll error:", e));
    }, 15_000);
  } else {
    process.exit(0);
  }
}

if (require.main === module) {
  main().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
