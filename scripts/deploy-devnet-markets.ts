import * as fs from "fs";
import * as path from "path";
import * as anchor from "@coral-xyz/anchor";
import {
  Keypair,
  PublicKey,
  SystemProgram,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import {
  MINT_SIZE,
  TOKEN_2022_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  createInitializeMintInstruction,
  createMintToInstruction,
  getAccount,
  getAssociatedTokenAddressSync,
  getMint,
} from "@solana/spl-token";
import { createConnection, loadKeypair, withRetry } from "./rpc";
import { SOL_CUSTODY, USDC_CUSTODY } from "./verify-and-cache-mainnet";
import { fetchMainnetCustodyTelemetry, syncDevnetCustodyMirror } from "./telemetry";
import { BOOTSTRAP_QUOTER_DISCLOSURE, postBootstrapQuotes } from "./quoter";
import { readOnChainUnixTimestamp, settleMarketWhenDue } from "./keeper";
import {
  ADAPTER_DEVNET_MIRROR,
  INTENT_BUY_LONG,
  INTENT_SELL_LONG,
  MIRROR_PROGRAM_ID,
  VISE_PROGRAM_ID,
  deriveMarketPdas,
  getPrograms,
  getUserMarketTokenAccounts,
} from "./vise-sdk";

async function ensureDevnetTestUsdcMint(
  conn: ReturnType<typeof createConnection>,
  deployer: Keypair,
  quoter: Keypair
): Promise<{ usdcMint: PublicKey; mintSetupTx?: string }> {
  const mintKpPath = path.resolve(__dirname, "..", "keypairs", "devnet-usdc-mint.json");
  let mintKp: Keypair;
  if (fs.existsSync(mintKpPath)) {
    mintKp = Keypair.fromSecretKey(
      Uint8Array.from(JSON.parse(fs.readFileSync(mintKpPath, "utf-8")))
    );
  } else {
    mintKp = Keypair.generate();
    fs.writeFileSync(mintKpPath, JSON.stringify(Array.from(mintKp.secretKey)), {
      mode: 0o600,
    });
  }

  const existing = await withRetry("getAccountInfo(usdcMint)", () =>
    conn.getAccountInfo(mintKp.publicKey, "confirmed")
  );
  let mintSetupTx: string | undefined;

  const deployerAta = getAssociatedTokenAddressSync(mintKp.publicKey, deployer.publicKey);
  const quoterAta = getAssociatedTokenAddressSync(mintKp.publicKey, quoter.publicKey);

  if (!existing) {
    const lamports = await conn.getMinimumBalanceForRentExemption(MINT_SIZE);
    const tx = new Transaction().add(
      SystemProgram.createAccount({
        fromPubkey: deployer.publicKey,
        newAccountPubkey: mintKp.publicKey,
        space: MINT_SIZE,
        lamports,
        programId: TOKEN_PROGRAM_ID,
      }),
      createInitializeMintInstruction(mintKp.publicKey, 6, deployer.publicKey, null),
      createAssociatedTokenAccountIdempotentInstruction(
        deployer.publicKey,
        deployerAta,
        deployer.publicKey,
        mintKp.publicKey
      ),
      createAssociatedTokenAccountIdempotentInstruction(
        deployer.publicKey,
        quoterAta,
        quoter.publicKey,
        mintKp.publicKey
      ),
      createMintToInstruction(
        mintKp.publicKey,
        deployerAta,
        deployer.publicKey,
        100_000_000_000 // 100,000 Test USDC
      ),
      createMintToInstruction(
        mintKp.publicKey,
        quoterAta,
        deployer.publicKey,
        100_000_000_000 // 100,000 Test USDC
      )
    );
    mintSetupTx = await withRetry("createDevnetUsdcMint", () =>
      sendAndConfirmTransaction(conn, tx, [deployer, mintKp])
    );
    console.log(
      `[setup] Created 6-decimal Devnet Test USDC mint ${mintKp.publicKey.toBase58()} (tx: ${mintSetupTx})`
    );
  } else {
    console.log(`[setup] Using existing Devnet Test USDC mint ${mintKp.publicKey.toBase58()}`);
  }

  return { usdcMint: mintKp.publicKey, mintSetupTx };
}

async function createMarketAndBook(
  conn: ReturnType<typeof createConnection>,
  deployer: Keypair,
  params: {
    custody: PublicKey;
    usdcMint: PublicKey;
    epochDurationSecs: number;
    notionalPerContract: number;
    capBps: number;
    minOrderQty: number;
    maxDriftSecs: number;
    keeperBountyLamports: number;
  }
) {
  const { vise } = getPrograms(conn, deployer);
  const chainTs = await readOnChainUnixTimestamp(conn);
  const pdas = deriveMarketPdas(params.custody, chainTs);

  const initMarketIx = await vise.methods
    .initializeMarket({
      epochStartSeed: new anchor.BN(chainTs),
      epochDurationSecs: new anchor.BN(params.epochDurationSecs),
      notionalPerContract: new anchor.BN(params.notionalPerContract),
      capBps: new anchor.BN(params.capBps),
      minOrderQty: new anchor.BN(params.minOrderQty),
      maxDriftSecs: new anchor.BN(params.maxDriftSecs),
      keeperBountyLamports: new anchor.BN(params.keeperBountyLamports),
      adapterVersion: ADAPTER_DEVNET_MIRROR,
    })
    .accountsStrict({
      creator: deployer.publicKey,
      custody: params.custody,
      market: pdas.market,
      usdcMint: params.usdcMint,
      settlementVault: pdas.settlementVault,
      longMint: pdas.longMint,
      shortMint: pdas.shortMint,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId,
    })
    .instruction();

  const initBookIx = await vise.methods
    .initializeOrderBook()
    .accountsStrict({
      payer: deployer.publicKey,
      market: pdas.market,
      orderBook: pdas.orderBook,
      usdcMint: params.usdcMint,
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

  const tx1 = new Transaction().add(initMarketIx);
  const initMarketTx = await withRetry("initializeMarket", () =>
    sendAndConfirmTransaction(conn, tx1, [deployer])
  );
  const tx2 = new Transaction().add(initBookIx);
  const initBookTx = await withRetry("initializeOrderBook", () =>
    sendAndConfirmTransaction(conn, tx2, [deployer])
  );

  return { pdas, epochStartSeed: chainTs, initMarketTx, initBookTx };
}

async function main() {
  const conn = createConnection("devnet");
  const deployer = loadKeypair("deployer");
  const quoter = loadKeypair("quoter");
  const keeper = loadKeypair("keeper");

  console.log("=== GATE 4: DEVNET DEPLOYMENT & END-TO-END VERIFICATION ===");
  const telemetry = await fetchMainnetCustodyTelemetry();
  console.log(
    `[1/6] Mainnet Telemetry -> SOL-collateral longs APR=${telemetry.sol.annualizedBorrowAprPct}% (util ${telemetry.sol.utilizationPct}%) | USDC-collateral shorts APR=${telemetry.usdc.annualizedBorrowAprPct}% (util ${telemetry.usdc.utilizationPct}%)`
  );

  const { usdcMint, mintSetupTx } = await ensureDevnetTestUsdcMint(conn, deployer, quoter);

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
  console.log(
    `[2/6] Synced Devnet Custody Mirrors -> SOL=${solMirror.mirrorPda.toBase58()} | USDC=${usdcMirror.mirrorPda.toBase58()}`
  );

  // ---------------------------------------------------------------------------
  // Market 1: Flagship 7-Day "SOL-collateral longs"
  // ---------------------------------------------------------------------------
  console.log(`[3/6] Deploying Flagship 7-Day "SOL-collateral longs" market...`);
  const flagship = await createMarketAndBook(conn, deployer, {
    custody: solMirror.mirrorPda,
    usdcMint,
    epochDurationSecs: 7 * 86_400, // 604,800s (7 days)
    notionalPerContract: 100_000_000, // $100
    capBps: 150, // 150 bps -> R_max = $1.50 (1,500,000 uUSDC)
    minOrderQty: 1,
    maxDriftSecs: 180,
    keeperBountyLamports: 10_000_000, // 0.01 SOL
  });

  const flagshipQuotesInitial = await postBootstrapQuotes(
    conn,
    quoter,
    flagship.pdas.market,
    telemetry.sol.annualizedBorrowAprPct,
    25
  );

  // Execute real devnet Atomic Mint-Match on Flagship market + Secondary fill, then refresh bootstrap book!
  const { vise: viseDeployer } = getPrograms(conn, deployer);
  const dAccsFlag = getUserMarketTokenAccounts(
    deployer.publicKey,
    usdcMint,
    flagship.pdas.longMint,
    flagship.pdas.shortMint
  );
  const topAskLong = flagshipQuotesInitial.ordersPlaced[2].impliedLongPriceMicroUsdc;
  const flagshipMintMatchIx = await viseDeployer.methods
    .placeOrder({
      intent: INTENT_BUY_LONG,
      price: new anchor.BN(topAskLong),
      qty: new anchor.BN(5),
      ioc: true,
      postOnly: false,
    })
    .accountsStrict({
      taker: deployer.publicKey,
      market: flagship.pdas.market,
      orderBook: flagship.pdas.orderBook,
      settlementVault: flagship.pdas.settlementVault,
      longMint: flagship.pdas.longMint,
      shortMint: flagship.pdas.shortMint,
      usdcEscrowVault: flagship.pdas.usdcEscrowVault,
      longEscrowVault: flagship.pdas.longEscrowVault,
      shortEscrowVault: flagship.pdas.shortEscrowVault,
      takerUsdc: dAccsFlag.usdcAta,
      takerLong: dAccsFlag.longAta,
      takerShort: dAccsFlag.shortAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();

  const flagshipMintMatchTx = await withRetry("flagshipMintMatch", () =>
    sendAndConfirmTransaction(
      conn,
      new Transaction().add(...dAccsFlag.ataInitIxs, flagshipMintMatchIx),
      [deployer]
    )
  );
  console.log(`  Flagship Atomic Mint-Match (5 contracts) tx: ${flagshipMintMatchTx}`);

  // Also execute 1 Secondary Fill (SellLong 2 contracts into quoter's BuyLong bid) so flagship tape displays multiple badge types!
  const topBidLong = flagshipQuotesInitial.ordersPlaced[0].impliedLongPriceMicroUsdc;
  const flagshipSecIx = await viseDeployer.methods
    .placeOrder({
      intent: INTENT_SELL_LONG,
      price: new anchor.BN(topBidLong),
      qty: new anchor.BN(2),
      ioc: true,
      postOnly: false,
    })
    .accountsStrict({
      taker: deployer.publicKey,
      market: flagship.pdas.market,
      orderBook: flagship.pdas.orderBook,
      settlementVault: flagship.pdas.settlementVault,
      longMint: flagship.pdas.longMint,
      shortMint: flagship.pdas.shortMint,
      usdcEscrowVault: flagship.pdas.usdcEscrowVault,
      longEscrowVault: flagship.pdas.longEscrowVault,
      shortEscrowVault: flagship.pdas.shortEscrowVault,
      takerUsdc: dAccsFlag.usdcAta,
      takerLong: dAccsFlag.longAta,
      takerShort: dAccsFlag.shortAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();
  const flagshipSecondaryTx = await withRetry("flagshipSecondaryFill", () =>
    sendAndConfirmTransaction(conn, new Transaction().add(flagshipSecIx), [deployer])
  );

  // Refresh full 4-level bootstrap quotes on flagship so browser wallets have full depth ready
  const flagshipQuotes = await postBootstrapQuotes(
    conn,
    quoter,
    flagship.pdas.market,
    telemetry.sol.annualizedBorrowAprPct,
    25
  );

  // ---------------------------------------------------------------------------
  // Market 2: Fast-Settling Demo "SOL-collateral longs (Fast Demo)" (40s epoch)
  // ---------------------------------------------------------------------------
  console.log(`[4/6] Deploying Fast-Settling Demo "SOL-collateral longs" market (40s epoch)...`);
  // Re-sync SOL mirror timestamp right before creating fast demo so opening_rate has ~0 lag
  await syncDevnetCustodyMirror(conn, deployer, SOL_CUSTODY, telemetry.solCustodyBytes);
  const fastDemo = await createMarketAndBook(conn, deployer, {
    custody: solMirror.mirrorPda,
    usdcMint,
    epochDurationSecs: 40,
    notionalPerContract: 100_000_000,
    capBps: 150,
    minOrderQty: 1,
    maxDriftSecs: 180,
    keeperBountyLamports: 10_000_000,
  });

  const demoQuotes = await postBootstrapQuotes(
    conn,
    quoter,
    fastDemo.pdas.market,
    telemetry.sol.annualizedBorrowAprPct,
    10
  );

  // Execute real devnet Atomic Mint-Match on Demo market (10 contracts)
  const dAccsDemo = getUserMarketTokenAccounts(
    deployer.publicKey,
    usdcMint,
    fastDemo.pdas.longMint,
    fastDemo.pdas.shortMint
  );
  const demoAskLong = demoQuotes.ordersPlaced[2].impliedLongPriceMicroUsdc;
  const demoMintMatchIx = await viseDeployer.methods
    .placeOrder({
      intent: INTENT_BUY_LONG,
      price: new anchor.BN(demoAskLong),
      qty: new anchor.BN(10),
      ioc: true,
      postOnly: false,
    })
    .accountsStrict({
      taker: deployer.publicKey,
      market: fastDemo.pdas.market,
      orderBook: fastDemo.pdas.orderBook,
      settlementVault: fastDemo.pdas.settlementVault,
      longMint: fastDemo.pdas.longMint,
      shortMint: fastDemo.pdas.shortMint,
      usdcEscrowVault: fastDemo.pdas.usdcEscrowVault,
      longEscrowVault: fastDemo.pdas.longEscrowVault,
      shortEscrowVault: fastDemo.pdas.shortEscrowVault,
      takerUsdc: dAccsDemo.usdcAta,
      takerLong: dAccsDemo.longAta,
      takerShort: dAccsDemo.shortAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();

  const demoMintMatchTx = await withRetry("demoMintMatch", () =>
    sendAndConfirmTransaction(
      conn,
      new Transaction().add(...dAccsDemo.ataInitIxs, demoMintMatchIx),
      [deployer]
    )
  );
  console.log(`  Demo Atomic Mint-Match (10 contracts) tx: ${demoMintMatchTx}`);

  // Keeper settles demo market right at expiry!
  console.log(`[5/6] Running permissionless Keeper to settle Fast Demo market at expiry...`);
  const settleReport = await settleMarketWhenDue(conn, keeper, fastDemo.pdas.market, 90);

  // Post-settlement unwind on Demo market: quoter cancels remaining resting orders & claims 10 Short,
  // then deployer redeems 10 Long and quoter redeems 10 Short -> settlement_vault drains to EXACT 0!
  const { vise: viseQuoter } = getPrograms(conn, quoter);
  const qAccsDemo = getUserMarketTokenAccounts(
    quoter.publicKey,
    usdcMint,
    fastDemo.pdas.longMint,
    fastDemo.pdas.shortMint
  );
  const demoBook = await viseQuoter.account.orderBook.fetch(fastDemo.pdas.orderBook);
  const quoterUnwindTxObj = new Transaction();
  for (const s of demoBook.orders as any[]) {
    if (s.active === 1 && s.owner.equals(quoter.publicKey)) {
      quoterUnwindTxObj.add(
        await viseQuoter.methods
          .cancelOrder(s.orderId)
          .accountsStrict({
            owner: quoter.publicKey,
            market: fastDemo.pdas.market,
            orderBook: fastDemo.pdas.orderBook,
            longMint: fastDemo.pdas.longMint,
            shortMint: fastDemo.pdas.shortMint,
            usdcEscrowVault: fastDemo.pdas.usdcEscrowVault,
            longEscrowVault: fastDemo.pdas.longEscrowVault,
            shortEscrowVault: fastDemo.pdas.shortEscrowVault,
            ownerUsdc: qAccsDemo.usdcAta,
            ownerLong: qAccsDemo.longAta,
            ownerShort: qAccsDemo.shortAta,
            tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID,
          })
          .instruction()
      );
    }
  }
  quoterUnwindTxObj.add(
    await viseQuoter.methods
      .claimProceeds()
      .accountsStrict({
        owner: quoter.publicKey,
        market: fastDemo.pdas.market,
        orderBook: fastDemo.pdas.orderBook,
        longMint: fastDemo.pdas.longMint,
        shortMint: fastDemo.pdas.shortMint,
        usdcEscrowVault: fastDemo.pdas.usdcEscrowVault,
        longEscrowVault: fastDemo.pdas.longEscrowVault,
        shortEscrowVault: fastDemo.pdas.shortEscrowVault,
        ownerUsdc: qAccsDemo.usdcAta,
        ownerLong: qAccsDemo.longAta,
        ownerShort: qAccsDemo.shortAta,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
      })
      .instruction(),
    await viseQuoter.methods
      .redeemShort(new anchor.BN(10))
      .accountsStrict({
        user: quoter.publicKey,
        market: fastDemo.pdas.market,
        settlementVault: fastDemo.pdas.settlementVault,
        shortMint: fastDemo.pdas.shortMint,
        userUsdc: qAccsDemo.usdcAta,
        userShort: qAccsDemo.shortAta,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
      })
      .instruction()
  );
  const demoRedeemShortTx = await withRetry("demoUnwindAndRedeemShort", () =>
    sendAndConfirmTransaction(conn, quoterUnwindTxObj, [quoter])
  );

  const demoRedeemLongIx = await viseDeployer.methods
    .redeemLong(new anchor.BN(10))
    .accountsStrict({
      user: deployer.publicKey,
      market: fastDemo.pdas.market,
      settlementVault: fastDemo.pdas.settlementVault,
      longMint: fastDemo.pdas.longMint,
      userUsdc: dAccsDemo.usdcAta,
      userLong: dAccsDemo.longAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();
  const demoRedeemLongTx = await withRetry("demoRedeemLong", () =>
    sendAndConfirmTransaction(conn, new Transaction().add(demoRedeemLongIx), [deployer])
  );

  // Verify ALL FOUR vaults and BOTH mint supplies on Fast Demo market equal EXACT ZERO on devnet!
  const [svAcc, ueAcc, leAcc, seAcc, lmInfo, smInfo] = await Promise.all([
    getAccount(conn, fastDemo.pdas.settlementVault, "confirmed", TOKEN_PROGRAM_ID),
    getAccount(conn, fastDemo.pdas.usdcEscrowVault, "confirmed", TOKEN_PROGRAM_ID),
    getAccount(conn, fastDemo.pdas.longEscrowVault, "confirmed", TOKEN_2022_PROGRAM_ID),
    getAccount(conn, fastDemo.pdas.shortEscrowVault, "confirmed", TOKEN_2022_PROGRAM_ID),
    getMint(conn, fastDemo.pdas.longMint, "confirmed", TOKEN_2022_PROGRAM_ID),
    getMint(conn, fastDemo.pdas.shortMint, "confirmed", TOKEN_2022_PROGRAM_ID),
  ]);
  console.log(
    `  Demo Post-Redemption Balances -> settlementVault=${svAcc.amount} | usdcEscrow=${ueAcc.amount} | longEscrow=${leAcc.amount} | shortEscrow=${seAcc.amount} | longSupply=${lmInfo.supply} | shortSupply=${smInfo.supply}`
  );
  if (
    svAcc.amount !== 0n ||
    ueAcc.amount !== 0n ||
    leAcc.amount !== 0n ||
    seAcc.amount !== 0n ||
    lmInfo.supply !== 0n ||
    smInfo.supply !== 0n
  ) {
    throw new Error("Demo market vaults/supplies did not drain to exact 0!");
  }

  // ---------------------------------------------------------------------------
  // Market 3: 7-Day "USDC-collateral shorts" (Addendum A8 ahead-of-schedule market)
  // ---------------------------------------------------------------------------
  console.log(`[6/6] Deploying 7-Day "USDC-collateral shorts" market (ahead-of-schedule A8)...`);
  const usdcShorts = await createMarketAndBook(conn, deployer, {
    custody: usdcMirror.mirrorPda,
    usdcMint,
    epochDurationSecs: 7 * 86_400,
    notionalPerContract: 100_000_000, // $100
    capBps: 50, // 50 bps -> R_max = $0.50 (500,000 uUSDC)
    minOrderQty: 1,
    maxDriftSecs: 180,
    keeperBountyLamports: 10_000_000,
  });
  const usdcQuotes = await postBootstrapQuotes(
    conn,
    quoter,
    usdcShorts.pdas.market,
    Math.max(2.5, telemetry.usdc.annualizedBorrowAprPct),
    25
  );

  const manifest = {
    generatedAtIso: new Date().toISOString(),
    cluster: "devnet",
    programs: {
      vise: VISE_PROGRAM_ID.toBase58(),
      viseCustodyMirror: MIRROR_PROGRAM_ID.toBase58(),
    },
    collateral: {
      usdcMint: usdcMint.toBase58(),
      decimals: 6,
      disclosure:
        "Devnet 6-decimal SPL Token test collateral mint controlled by deployer for interactive devnet trading & testing (Circle's devnet USDC mint is non-mintable).",
      mintSetupTx: mintSetupTx ?? null,
    },
    wallets: {
      deployer: deployer.publicKey.toBase58(),
      quoter: quoter.publicKey.toBase58(),
      keeper: keeper.publicKey.toBase58(),
      bootstrapQuoterDisclosure: BOOTSTRAP_QUOTER_DISCLOSURE,
    },
    custodyMirrors: {
      sol: {
        mirrorPda: solMirror.mirrorPda.toBase58(),
        canonicalMainnetCustody: SOL_CUSTODY.toBase58(),
        scopeName: "SOL-collateral longs",
        syncTxSignatures: solMirror.txSignatures,
      },
      usdc: {
        mirrorPda: usdcMirror.mirrorPda.toBase58(),
        canonicalMainnetCustody: USDC_CUSTODY.toBase58(),
        scopeName: "USDC-collateral shorts",
        syncTxSignatures: usdcMirror.txSignatures,
      },
    },
    markets: {
      flagshipSol7d: {
        name: "SOL-collateral longs (7-Day Flagship)",
        accumulatorScope: "SOL Custody fundingRateState.cumulativeInterestRate (SOL-collateral longs)",
        custody: solMirror.mirrorPda.toBase58(),
        epochStartSeed: flagship.epochStartSeed,
        market: flagship.pdas.market.toBase58(),
        orderBook: flagship.pdas.orderBook.toBase58(),
        settlementVault: flagship.pdas.settlementVault.toBase58(),
        longMint: flagship.pdas.longMint.toBase58(),
        shortMint: flagship.pdas.shortMint.toBase58(),
        usdcEscrowVault: flagship.pdas.usdcEscrowVault.toBase58(),
        longEscrowVault: flagship.pdas.longEscrowVault.toBase58(),
        shortEscrowVault: flagship.pdas.shortEscrowVault.toBase58(),
        notionalPerContractMicroUsdc: 100_000_000,
        capBps: 150,
        rMaxMicroUsdc: 1_500_000,
        txSignatures: {
          initializeMarket: flagship.initMarketTx,
          initializeOrderBook: flagship.initBookTx,
          initialBootstrapQuotes: flagshipQuotesInitial.txSignature,
          atomicMintMatch: flagshipMintMatchTx,
          secondaryFill: flagshipSecondaryTx,
          refreshedBootstrapQuotes: flagshipQuotes.txSignature,
        },
      },
      fastDemoSol: {
        name: "SOL-collateral longs (40s Fast-Settling Demo — Settled & Drained)",
        accumulatorScope: "SOL Custody fundingRateState.cumulativeInterestRate (SOL-collateral longs)",
        custody: solMirror.mirrorPda.toBase58(),
        epochStartSeed: fastDemo.epochStartSeed,
        market: fastDemo.pdas.market.toBase58(),
        orderBook: fastDemo.pdas.orderBook.toBase58(),
        settlementVault: fastDemo.pdas.settlementVault.toBase58(),
        longMint: fastDemo.pdas.longMint.toBase58(),
        shortMint: fastDemo.pdas.shortMint.toBase58(),
        usdcEscrowVault: fastDemo.pdas.usdcEscrowVault.toBase58(),
        longEscrowVault: fastDemo.pdas.longEscrowVault.toBase58(),
        shortEscrowVault: fastDemo.pdas.shortEscrowVault.toBase58(),
        notionalPerContractMicroUsdc: 100_000_000,
        capBps: 150,
        rMaxMicroUsdc: 1_500_000,
        settlementReport: settleReport,
        postRedemptionVaultBalances: {
          settlementVault: Number(svAcc.amount),
          usdcEscrowVault: Number(ueAcc.amount),
          longEscrowVault: Number(leAcc.amount),
          shortEscrowVault: Number(seAcc.amount),
          longMintSupply: Number(lmInfo.supply),
          shortMintSupply: Number(smInfo.supply),
        },
        txSignatures: {
          initializeMarket: fastDemo.initMarketTx,
          initializeOrderBook: fastDemo.initBookTx,
          bootstrapQuotes: demoQuotes.txSignature,
          atomicMintMatch: demoMintMatchTx,
          keeperSettle: settleReport.txSignature,
          unwindAndRedeemShort: demoRedeemShortTx,
          redeemLong: demoRedeemLongTx,
        },
      },
      usdcShorts7d: {
        name: "USDC-collateral shorts (7-Day Market)",
        accumulatorScope:
          "USDC Custody fundingRateState.cumulativeInterestRate (USDC-collateral shorts only — excludes USDT/JupUSD shorts)",
        custody: usdcMirror.mirrorPda.toBase58(),
        epochStartSeed: usdcShorts.epochStartSeed,
        market: usdcShorts.pdas.market.toBase58(),
        orderBook: usdcShorts.pdas.orderBook.toBase58(),
        settlementVault: usdcShorts.pdas.settlementVault.toBase58(),
        longMint: usdcShorts.pdas.longMint.toBase58(),
        shortMint: usdcShorts.pdas.shortMint.toBase58(),
        usdcEscrowVault: usdcShorts.pdas.usdcEscrowVault.toBase58(),
        longEscrowVault: usdcShorts.pdas.longEscrowVault.toBase58(),
        shortEscrowVault: usdcShorts.pdas.shortEscrowVault.toBase58(),
        notionalPerContractMicroUsdc: 100_000_000,
        capBps: 50,
        rMaxMicroUsdc: 500_000,
        txSignatures: {
          initializeMarket: usdcShorts.initMarketTx,
          initializeOrderBook: usdcShorts.initBookTx,
          bootstrapQuotes: usdcQuotes.txSignature,
        },
      },
    },
  };

  const outPath = path.resolve(__dirname, "..", "data", "devnet_markets.json");
  fs.writeFileSync(outPath, JSON.stringify(manifest, null, 2));
  console.log(`\n=== GATE 4 COMPLETE: Saved manifest to ${outPath} ===`);
}

main()
  .then(() => process.exit(0))
  .catch((err) => {
    console.error(err);
    process.exit(1);
  });
