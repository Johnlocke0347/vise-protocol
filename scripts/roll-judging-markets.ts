import * as fs from "fs";
import * as path from "path";
import * as anchor from "@coral-xyz/anchor";
import {
  Connection,
  Keypair,
  PublicKey,
  SystemProgram,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import {
  TOKEN_2022_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  createMintToInstruction,
  getAccount,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { createConnection, loadKeypair, loadMintAuthorityKeypair, withRetry } from "./rpc";
import { SOL_CUSTODY, USDC_CUSTODY } from "./verify-and-cache-mainnet";
import { fetchMainnetCustodyTelemetry, syncDevnetCustodyMirror } from "./telemetry";
import { readOnChainUnixTimestamp } from "./keeper";
import {
  ADAPTER_DEVNET_MIRROR,
  INTENT_BUY_LONG,
  INTENT_BUY_SHORT,
  deriveMarketPdas,
  getPrograms,
  getUserMarketTokenAccounts,
} from "./vise-sdk";

const FOURTEEN_DAYS_SECS = 14 * 86_400; // 1,209,600s (stays active across Dec 9–15 judging window)

interface RollMarketSpec {
  manifestKey: "flagshipSol7d" | "usdcShorts7d";
  displayName: string;
  accumulatorScope: string;
  custodyMirror: PublicKey;
  notionalPerContract: number;
  capBps: number;
  rMax: number;
  liveAprPct: number;
  qtyPerLevel: number;
}

async function ensureQuoterTestUsdc(
  conn: Connection,
  feePayer: Keypair,
  quoter: Keypair,
  usdcMint: PublicKey,
  minBalanceMicroUsdc = 10_000_000_000n // 10,000 Test USDC
) {
  const quoterAta = getAssociatedTokenAddressSync(usdcMint, quoter.publicKey, true);
  let cur = 0n;
  try {
    const acc = await getAccount(conn, quoterAta, "confirmed", TOKEN_PROGRAM_ID);
    cur = acc.amount;
  } catch {
    cur = 0n;
  }
  if (cur >= minBalanceMicroUsdc) return;

  // Uses dedicated MINT_AUTHORITY_KEYPAIR_PATH (default keypairs/faucet-authority.json), never deployer.json
  const mintAuthority = loadMintAuthorityKeypair();
  const topUp = minBalanceMicroUsdc - cur;
  const tx = new Transaction().add(
    createAssociatedTokenAccountIdempotentInstruction(
      feePayer.publicKey,
      quoterAta,
      quoter.publicKey,
      usdcMint,
      TOKEN_PROGRAM_ID
    ),
    createMintToInstruction(
      usdcMint,
      quoterAta,
      mintAuthority.publicKey,
      topUp,
      [],
      TOKEN_PROGRAM_ID
    )
  );
  const signers = feePayer.publicKey.equals(mintAuthority.publicKey)
    ? [feePayer]
    : [feePayer, mintAuthority];
  const sig = await withRetry("topUpQuoterTestUsdc", () =>
    sendAndConfirmTransaction(conn, tx, signers)
  );
  console.log(`[roll] Topped up quoter Test USDC by ${Number(topUp) / 1e6} USDC (tx: ${sig})`);
}

async function postDeepMultiLevelBootstrapQuotes(
  conn: Connection,
  quoter: Keypair,
  marketPubkey: PublicKey,
  spec: RollMarketSpec
): Promise<{ txSignatures: string[]; levelsCount: number; midLongMicroUsdc: number }> {
  const { vise } = getPrograms(conn, quoter);
  const marketAcc = await withRetry("fetch(RateMarket)", () =>
    vise.account.rateMarket.fetch(marketPubkey)
  );
  const bookAcc = await withRetry("fetch(OrderBook)", () =>
    vise.account.orderBook.fetch(marketAcc.orderBook)
  );

  const fairLongRaw = Math.round(
    spec.notionalPerContract * (spec.liveAprPct / 100) * (FOURTEEN_DAYS_SECS / (365 * 86_400))
  );
  const midLong = Math.min(
    Math.floor(spec.rMax * 0.72),
    Math.max(Math.floor(spec.rMax * 0.12), fairLongRaw)
  );
  const step = Math.max(5_000, Math.round(spec.rMax * 0.015)); // 1.5% of R_max per price level (9,000 uUSDC for 60 bps USDC, 45,000 for 300 bps SOL)

  // 4 resting Bid levels (BuyLong) + 4 resting Ask levels (BuyShort synthetic Ask) = 8 deep levels
  const orders: Array<{ intent: number; rawPrice: number; normLong: number; qty: number }> = [];
  for (let lv = 1; lv <= 4; lv++) {
    const bidLong = Math.max(1, midLong - lv * step);
    const askLong = Math.min(spec.rMax - 1, midLong + lv * step);
    const shortRawPrice = spec.rMax - askLong;
    if (
      bidLong < 1 ||
      bidLong >= spec.rMax ||
      askLong < 1 ||
      askLong >= spec.rMax ||
      shortRawPrice < 1 ||
      shortRawPrice >= spec.rMax ||
      bidLong >= askLong
    ) {
      throw new Error(
        `Invalid quote level ${lv} for ${spec.manifestKey}: bidLong=${bidLong}, askLong=${askLong}, rMax=${spec.rMax}`
      );
    }
    orders.push({
      intent: INTENT_BUY_LONG,
      rawPrice: bidLong,
      normLong: bidLong,
      qty: spec.qtyPerLevel,
    });
    orders.push({
      intent: INTENT_BUY_SHORT,
      rawPrice: shortRawPrice,
      normLong: askLong,
      qty: spec.qtyPerLevel,
    });
  }

  const { usdcAta, longAta, shortAta, ataInitIxs } = getUserMarketTokenAccounts(
    quoter.publicKey,
    marketAcc.usdcMint,
    marketAcc.longMint,
    marketAcc.shortMint,
    quoter.publicKey
  );

  // Split 8 orders into 2 clean transactions of 4 orders each to stay comfortably below packet limits
  const txSignatures: string[] = [];
  for (let batch = 0; batch < 2; batch++) {
    const slice = orders.slice(batch * 4, batch * 4 + 4);
    const tx = new Transaction();
    if (batch === 0) tx.add(...ataInitIxs);
    for (const o of slice) {
      tx.add(
        await vise.methods
          .placeOrder({
            intent: o.intent,
            price: new anchor.BN(o.rawPrice),
            qty: new anchor.BN(o.qty),
            ioc: false,
            postOnly: true,
          })
          .accountsStrict({
            taker: quoter.publicKey,
            market: marketPubkey,
            orderBook: marketAcc.orderBook,
            settlementVault: marketAcc.settlementVault,
            longMint: marketAcc.longMint,
            shortMint: marketAcc.shortMint,
            usdcEscrowVault: bookAcc.usdcEscrowVault,
            longEscrowVault: bookAcc.longEscrowVault,
            shortEscrowVault: bookAcc.shortEscrowVault,
            takerUsdc: usdcAta,
            takerLong: longAta,
            takerShort: shortAta,
            tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID,
          })
          .instruction()
      );
    }
    const sig = await withRetry(`postDeepQuotesBatch${batch + 1}`, () =>
      sendAndConfirmTransaction(conn, tx, [quoter])
    );
    txSignatures.push(sig);
  }

  return { txSignatures, levelsCount: orders.length, midLongMicroUsdc: midLong };
}

function shortPubkey(pk: string): string {
  return `${pk.slice(0, 4)}...${pk.slice(-4)}`;
}

function formatReadmeMarketTable(manifest: any): string {
  const sol = manifest.markets.flagshipSol7d;
  const demo = manifest.markets.fastDemoSol;
  const usdc = manifest.markets.usdcShorts7d;
  const row = (label: string, scope: string, m: any) =>
    `| **${label}** | ${scope} | [\`${shortPubkey(m.market)}\` ↗](https://solscan.io/account/${m.market}?cluster=devnet) | [\`${shortPubkey(m.orderBook)}\` ↗](https://solscan.io/account/${m.orderBook}?cluster=devnet) | \`${m.capBps} bps\` / \`$${(m.rMaxMicroUsdc / 1e6).toFixed(2)}\` |`;

  return [
    "| Market | Accumulator Scope | RateMarket PDA | OrderBook PDA | Cap / `R_max` |",
    "| --- | --- | --- | --- | --- |",
    row("Flagship 14-Day `SOL-collateral longs`", "SOL Custody `cumulativeInterestRate`", sol),
    row("40s Fast Demo `SOL-collateral longs` (Settled & Drained to `0`)", "SOL Custody `cumulativeInterestRate`", demo),
    row(
      "14-Day `USDC-collateral shorts` *(ahead-of-schedule A8)*",
      "USDC Custody `cumulativeInterestRate` (USDC-collateral shorts only)",
      usdc
    ),
  ].join("\n");
}

function writeJsonAtomic(filePath: string, payload: unknown) {
  const tmpPath = `${filePath}.tmp`;
  fs.writeFileSync(tmpPath, JSON.stringify(payload, null, 2) + "\n");
  fs.renameSync(tmpPath, filePath);
}

async function main() {
  const dryRun = process.argv.includes("--dry-run");
  const rootManifestPath = path.resolve(__dirname, "..", "data", "devnet_markets.json");
  const appManifestPath = path.resolve(__dirname, "..", "app", "src", "data", "devnet_markets.json");

  const existingManifest = JSON.parse(fs.readFileSync(rootManifestPath, "utf-8"));
  const usdcMint = new PublicKey(existingManifest.collateral.usdcMint);

  console.log(
    `=== VISE JUDGING-WINDOW 14-DAY MARKET ROLLOVER (${dryRun ? "DRY-RUN" : "LIVE DEVNET"}) ===`
  );
  const telemetry = await fetchMainnetCustodyTelemetry();
  console.log(
    `Live Mainnet Telemetry -> SOL-collateral longs: ${telemetry.sol.annualizedBorrowAprPct.toFixed(
      2
    )}% APR (${telemetry.sol.utilizationPct.toFixed(2)}% util) | USDC-collateral shorts: ${telemetry.usdc.annualizedBorrowAprPct.toFixed(
      2
    )}% APR (${telemetry.usdc.utilizationPct.toFixed(2)}% util)`
  );

  const nowDate = new Date();
  const expiryDate = new Date(nowDate.getTime() + FOURTEEN_DAYS_SECS * 1000);
  console.log(
    `14-Day Tenor Window: ${nowDate.toISOString()} -> ${expiryDate.toISOString()} (covers Dec 9–15 judging)`
  );

  if (dryRun) {
    console.log("Planned 14-day Devnet markets (no on-chain transactions sent in --dry-run):");
    console.log(
      "  1. SOL-collateral longs (14-day): notional=$100, cap_bps=300, r_max=$3.00 (~78.21% APR cap), 8 deep levels x 60 contracts"
    );
    console.log(
      "  2. USDC-collateral shorts (14-day): notional=$100, cap_bps=60, r_max=$0.60 (~15.64% APR cap vs 15.0% mainnet USDC curve max), 8 deep levels x 60 contracts"
    );
    console.log(`  3. Would atomically update:\n     - ${rootManifestPath}\n     - ${appManifestPath}`);
    console.log(
      "\nREADME.md Market Table format (live run prints final deployed PDAs ready to paste into Section 6):"
    );
    console.log(
      formatReadmeMarketTable({
        markets: {
          flagshipSol7d: {
            market: "<NEW_SOL_14D_MARKET_PDA>",
            orderBook: "<NEW_SOL_14D_ORDERBOOK_PDA>",
            capBps: 300,
            rMaxMicroUsdc: 3_000_000,
          },
          fastDemoSol: existingManifest.markets.fastDemoSol,
          usdcShorts7d: {
            market: "<NEW_USDC_14D_MARKET_PDA>",
            orderBook: "<NEW_USDC_14D_ORDERBOOK_PDA>",
            capBps: 60,
            rMaxMicroUsdc: 600_000,
          },
        },
      })
    );
    return;
  }

  const conn = createConnection("devnet");
  const deployer = loadKeypair("deployer");
  const quoter = loadKeypair("quoter");
  const { vise } = getPrograms(conn, deployer);

  await ensureQuoterTestUsdc(conn, deployer, quoter, usdcMint);

  const solMirror = await syncDevnetCustodyMirror(
    conn,
    deployer,
    SOL_CUSTODY,
    telemetry.solCustodyBytes
  );
  const usdcMirror = await syncDevnetCustodyMirror(
    conn,
    deployer,
    USDC_CUSTODY,
    telemetry.usdcCustodyBytes
  );

  const specs: RollMarketSpec[] = [
    {
      manifestKey: "flagshipSol7d",
      displayName: "SOL-collateral longs (14-Day Judging Flagship)",
      accumulatorScope:
        "SOL Custody fundingRateState.cumulativeInterestRate (SOL-collateral longs)",
      custodyMirror: solMirror.mirrorPda,
      notionalPerContract: 100_000_000,
      capBps: 300,
      rMax: 3_000_000,
      liveAprPct: telemetry.sol.annualizedBorrowAprPct,
      qtyPerLevel: 60,
    },
    {
      manifestKey: "usdcShorts7d",
      displayName: "USDC-collateral shorts (14-Day Judging Market)",
      accumulatorScope:
        "USDC Custody fundingRateState.cumulativeInterestRate (USDC-collateral shorts only — excludes USDT/JupUSD shorts)",
      custodyMirror: usdcMirror.mirrorPda,
      notionalPerContract: 100_000_000,
      // Mainnet USDC Custody JumpRateState maxRateBps = 1500 (15.0% APR => 57.53 bps over 14d).
      // cap_bps = 60 ($0.60 R_max, ~15.64% APR) satisfies exact integer divisibility (100e6 * 60 / 10_000 = 600_000)
      // while avoiding dead over-collateralization from an unreachable 200 bps (~52% APR) cap.
      capBps: 60,
      rMax: 600_000,
      liveAprPct: Math.max(3.0, telemetry.usdc.annualizedBorrowAprPct),
      qtyPerLevel: 60,
    },
  ];

  const updatedManifest = JSON.parse(JSON.stringify(existingManifest));
  updatedManifest.generatedAtIso = new Date().toISOString();
  updatedManifest.custodyMirrors.sol.syncTxSignatures = solMirror.txSignatures;
  updatedManifest.custodyMirrors.usdc.syncTxSignatures = usdcMirror.txSignatures;

  for (const spec of specs) {
    const chainTs = await readOnChainUnixTimestamp(conn);
    const pdas = deriveMarketPdas(spec.custodyMirror, chainTs);

    const initMarketTx = await withRetry(`initMarket(${spec.manifestKey})`, async () => {
      const ix = await vise.methods
        .initializeMarket({
          epochStartSeed: new anchor.BN(chainTs),
          epochDurationSecs: new anchor.BN(FOURTEEN_DAYS_SECS),
          notionalPerContract: new anchor.BN(spec.notionalPerContract),
          capBps: new anchor.BN(spec.capBps),
          minOrderQty: new anchor.BN(1),
          maxDriftSecs: new anchor.BN(180),
          keeperBountyLamports: new anchor.BN(10_000_000),
          adapterVersion: ADAPTER_DEVNET_MIRROR,
        })
        .accountsStrict({
          creator: deployer.publicKey,
          custody: spec.custodyMirror,
          market: pdas.market,
          usdcMint,
          settlementVault: pdas.settlementVault,
          longMint: pdas.longMint,
          shortMint: pdas.shortMint,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
        })
        .instruction();
      return await sendAndConfirmTransaction(conn, new Transaction().add(ix), [deployer]);
    });

    const initBookTx = await withRetry(`initBook(${spec.manifestKey})`, async () => {
      const ix = await vise.methods
        .initializeOrderBook()
        .accountsStrict({
          payer: deployer.publicKey,
          market: pdas.market,
          orderBook: pdas.orderBook,
          usdcMint,
          longMint: pdas.longMint,
          shortMint: pdas.shortMint,
          usdcEscrowVault: pdas.usdcEscrowVault,
          longEscrowVault: pdas.longEscrowVault,
          shortEscrowVault: pdas.shortEscrowVault,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
        })
        .instruction();
      return await sendAndConfirmTransaction(conn, new Transaction().add(ix), [deployer]);
    });

    const quoteRes = await postDeepMultiLevelBootstrapQuotes(conn, quoter, pdas.market, spec);

    updatedManifest.markets[spec.manifestKey] = {
      name: spec.displayName,
      accumulatorScope: spec.accumulatorScope,
      custody: spec.custodyMirror.toBase58(),
      epochStartSeed: chainTs,
      market: pdas.market.toBase58(),
      orderBook: pdas.orderBook.toBase58(),
      settlementVault: pdas.settlementVault.toBase58(),
      longMint: pdas.longMint.toBase58(),
      shortMint: pdas.shortMint.toBase58(),
      usdcEscrowVault: pdas.usdcEscrowVault.toBase58(),
      longEscrowVault: pdas.longEscrowVault.toBase58(),
      shortEscrowVault: pdas.shortEscrowVault.toBase58(),
      notionalPerContractMicroUsdc: spec.notionalPerContract,
      capBps: spec.capBps,
      rMaxMicroUsdc: spec.rMax,
      txSignatures: {
        initializeMarket: initMarketTx,
        initializeOrderBook: initBookTx,
        bootstrapQuotesBatch1: quoteRes.txSignatures[0],
        bootstrapQuotesBatch2: quoteRes.txSignatures[1],
      },
    };

    console.log(
      `[roll] Deployed ${spec.displayName}\n` +
        `       Market:    ${pdas.market.toBase58()}\n` +
        `       OrderBook: ${pdas.orderBook.toBase58()}\n` +
        `       Depth:     ${quoteRes.levelsCount} resting levels x ${spec.qtyPerLevel} contracts (mid Long=$${(
          quoteRes.midLongMicroUsdc / 1e6
        ).toFixed(4)})`
    );
  }

  writeJsonAtomic(rootManifestPath, updatedManifest);
  writeJsonAtomic(appManifestPath, updatedManifest);
  console.log(
    `=== ROLLOVER COMPLETE: Atomically updated data/devnet_markets.json & app/src/data/devnet_markets.json ===`
  );
  console.log("\n=== PASTE INTO README.md (Section 6 — Deployed Devnet Markets) ===");
  console.log(formatReadmeMarketTable(updatedManifest));
}

if (require.main === module) {
  main()
    .then(() => process.exit(0))
    .catch((err) => {
      console.error(err);
      process.exit(1);
    });
}
