import * as fs from "fs";
import * as path from "path";
import * as anchor from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import { TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import { createConnection, loadKeypair, withRetry } from "./rpc";
import {
  INTENT_BUY_LONG,
  INTENT_BUY_SHORT,
  getPrograms,
  getUserMarketTokenAccounts,
} from "./vise-sdk";

export const BOOTSTRAP_QUOTER_DISCLOSURE =
  "REFERENCE BOOTSTRAP QUOTER (Addendum A7): Quotes posted by this wallet are transparent programmatic bootstrap liquidity seeded from live mainnet Jupiter Custody borrow APR, NOT organic third-party market-maker flow.";

export interface BootstrapQuoteResult {
  market: string;
  quoterWallet: string;
  disclosure: string;
  impliedFairAprPct: number;
  midLongPriceMicroUsdc: number;
  ordersPlaced: Array<{
    intentLabel: string;
    rawPriceMicroUsdc: number;
    impliedLongPriceMicroUsdc: number;
    qty: number;
  }>;
  txSignature: string;
}

/**
 * Posts two-sided programmatic bootstrap liquidity (`BuyLong` bids + synthetic `BuyShort` asks)
 * around the live mainnet borrow APR so takers on either side execute immediate Atomic Mint-Matches.
 */
export async function postBootstrapQuotes(
  conn: Connection,
  quoter: Keypair,
  marketPubkey: PublicKey,
  annualizedAprPct: number,
  qtyPerLevel = 15
): Promise<BootstrapQuoteResult> {
  const { vise } = getPrograms(conn, quoter);
  const marketAcc = await withRetry("fetch(RateMarket)", () =>
    vise.account.rateMarket.fetch(marketPubkey)
  );
  const orderBookPubkey = marketAcc.orderBook;
  const bookAcc = await withRetry("fetch(OrderBook)", () =>
    vise.account.orderBook.fetch(orderBookPubkey)
  );

  const notional = Number(marketAcc.notionalPerContract.toString());
  const rMax = Number(marketAcc.rMax.toString());
  const epochDurationSecs =
    Number(marketAcc.epochEnd.toString()) - Number(marketAcc.epochStart.toString());

  // Fair uncapped expected borrow cost over nominal 7-day-equivalent or actual market tenor:
  // For ultra-short demo epochs (< 1h), anchor fair mid to a 7-day-equivalent carry ratio of R_max
  // so quotes sit at realistic economics (~16-20% of R_max) rather than rounding down to 1 uUSDC.
  const pricingHorizonSecs = epochDurationSecs < 3600 ? 7 * 86_400 : epochDurationSecs;
  const rawFairLong = Math.round(
    notional * (annualizedAprPct / 100) * (pricingHorizonSecs / (365 * 86_400))
  );
  const midLong = Math.min(
    Math.floor(rMax * 0.75),
    Math.max(Math.floor(rMax * 0.12), rawFairLong)
  );
  const halfSpread = Math.max(5_000, Math.round(rMax * 0.02)); // ~2% of R_max half-spread

  const bid1Long = Math.max(1, midLong - halfSpread);
  const bid2Long = Math.max(1, midLong - 2 * halfSpread);
  const ask1Long = Math.min(rMax - 1, midLong + halfSpread);
  const ask2Long = Math.min(rMax - 1, midLong + 2 * halfSpread);

  const { usdcAta, longAta, shortAta, ataInitIxs } = getUserMarketTokenAccounts(
    quoter.publicKey,
    marketAcc.usdcMint,
    marketAcc.longMint,
    marketAcc.shortMint,
    quoter.publicKey
  );

  // Cancel any existing resting orders from `quoter` first so quotes refresh cleanly without self-crossing
  const cancelIxs = [];
  for (const slot of bookAcc.orders as any[]) {
    if (slot.active === 1 && slot.owner.equals(quoter.publicKey)) {
      cancelIxs.push(
        await vise.methods
          .cancelOrder(slot.orderId)
          .accountsStrict({
            owner: quoter.publicKey,
            market: marketPubkey,
            orderBook: orderBookPubkey,
            longMint: marketAcc.longMint,
            shortMint: marketAcc.shortMint,
            usdcEscrowVault: bookAcc.usdcEscrowVault,
            longEscrowVault: bookAcc.longEscrowVault,
            shortEscrowVault: bookAcc.shortEscrowVault,
            ownerUsdc: usdcAta,
            ownerLong: longAta,
            ownerShort: shortAta,
            tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID,
          })
          .instruction()
      );
    }
  }
  if (cancelIxs.length > 0) {
    const cancelTx = new Transaction().add(...ataInitIxs, ...cancelIxs);
    await withRetry("quoterCancelExisting", () =>
      sendAndConfirmTransaction(conn, cancelTx, [quoter])
    );
  }

  const levels = [
    {
      intent: INTENT_BUY_LONG,
      intentLabel: "BuyLong (Bid)",
      rawPrice: bid1Long,
      normLongPrice: bid1Long,
      qty: qtyPerLevel,
    },
    {
      intent: INTENT_BUY_LONG,
      intentLabel: "BuyLong (Bid L2)",
      rawPrice: bid2Long,
      normLongPrice: bid2Long,
      qty: qtyPerLevel,
    },
    {
      intent: INTENT_BUY_SHORT,
      intentLabel: "BuyShort (Synthetic Ask on Long)",
      rawPrice: rMax - ask1Long,
      normLongPrice: ask1Long,
      qty: qtyPerLevel,
    },
    {
      intent: INTENT_BUY_SHORT,
      intentLabel: "BuyShort (Synthetic Ask on Long L2)",
      rawPrice: rMax - ask2Long,
      normLongPrice: ask2Long,
      qty: qtyPerLevel,
    },
  ];

  const tx = new Transaction().add(...ataInitIxs);
  for (const lv of levels) {
    const ix = await vise.methods
      .placeOrder({
        intent: lv.intent,
        price: new anchor.BN(lv.rawPrice),
        qty: new anchor.BN(lv.qty),
        ioc: false,
        postOnly: true,
      })
      .accountsStrict({
        taker: quoter.publicKey,
        market: marketPubkey,
        orderBook: orderBookPubkey,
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
      .instruction();
    tx.add(ix);
  }

  const sig = await withRetry("postBootstrapQuotes", () =>
    sendAndConfirmTransaction(conn, tx, [quoter])
  );

  console.log(`[quoter — REFERENCE BOOTSTRAP, NOT ORGANIC LIQUIDITY]`);
  console.log(`  Market: ${marketPubkey.toBase58()} | Quoter: ${quoter.publicKey.toBase58()}`);
  console.log(
    `  Fair APR=${annualizedAprPct.toFixed(2)}% | Mid Long=${(midLong / 1e6).toFixed(4)} USDC | Bids=[${(
      bid1Long / 1e6
    ).toFixed(4)}, ${(bid2Long / 1e6).toFixed(4)}] | Asks=[${(ask1Long / 1e6).toFixed(4)}, ${(
      ask2Long / 1e6
    ).toFixed(4)}] | Tx=${sig}`
  );

  return {
    market: marketPubkey.toBase58(),
    quoterWallet: quoter.publicKey.toBase58(),
    disclosure: BOOTSTRAP_QUOTER_DISCLOSURE,
    impliedFairAprPct: annualizedAprPct,
    midLongPriceMicroUsdc: midLong,
    ordersPlaced: levels.map((l) => ({
      intentLabel: l.intentLabel,
      rawPriceMicroUsdc: l.rawPrice,
      impliedLongPriceMicroUsdc: l.normLongPrice,
      qty: l.qty,
    })),
    txSignature: sig,
  };
}

async function main() {
  const conn = createConnection("devnet");
  const quoter = loadKeypair("quoter");
  const marketIdx = process.argv.indexOf("--market");
  let marketStr = marketIdx >= 0 ? process.argv[marketIdx + 1] : undefined;

  if (!marketStr) {
    const devnetManifest = path.resolve(__dirname, "..", "data", "devnet_markets.json");
    if (fs.existsSync(devnetManifest)) {
      const m = JSON.parse(fs.readFileSync(devnetManifest, "utf-8"));
      marketStr = m.markets?.flagshipSol7d?.market;
    }
  }
  if (!marketStr) {
    throw new Error("Pass --market <PUBKEY> or initialize markets first");
  }

  const telPath = path.resolve(__dirname, "..", "data", "live_telemetry.json");
  const apr = fs.existsSync(telPath)
    ? JSON.parse(fs.readFileSync(telPath, "utf-8")).custodies.sol.annualizedBorrowAprPct
    : 13.54;

  await postBootstrapQuotes(conn, quoter, new PublicKey(marketStr), apr);
}

if (require.main === module) {
  main()
    .then(() => process.exit(0))
    .catch((err) => {
      console.error(err);
      process.exit(1);
    });
}
