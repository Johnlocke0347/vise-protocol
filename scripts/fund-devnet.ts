import {
  LAMPORTS_PER_SOL,
  SystemProgram,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import { createConnection, loadKeypair, withRetry } from "./rpc";

async function main() {
  const conn = createConnection("devnet");
  const deployer = loadKeypair("deployer");
  const quoter = loadKeypair("quoter");
  const keeper = loadKeypair("keeper");

  console.log(`Deployer: ${deployer.publicKey.toBase58()}`);
  console.log(`Quoter:   ${quoter.publicKey.toBase58()}`);
  console.log(`Keeper:   ${keeper.publicKey.toBase58()}`);

  const checkOnly = process.argv.includes("--check");
  const targetSubWalletLamports = Math.floor(0.5 * LAMPORTS_PER_SOL);

  const getBalances = async () => {
    const [d, q, k] = await withRetry("getMultipleAccountsInfo(wallets)", () =>
      Promise.all([
        conn.getBalance(deployer.publicKey),
        conn.getBalance(quoter.publicKey),
        conn.getBalance(keeper.publicKey),
      ])
    );
    return { deployer: d, quoter: q, keeper: k };
  };

  let bals = await getBalances();
  console.log(
    `Current devnet balances -> deployer: ${(
      bals.deployer / LAMPORTS_PER_SOL
    ).toFixed(4)} SOL | quoter: ${(bals.quoter / LAMPORTS_PER_SOL).toFixed(
      4
    )} SOL | keeper: ${(bals.keeper / LAMPORTS_PER_SOL).toFixed(4)} SOL`
  );

  if (checkOnly) {
    return;
  }

  // Try opportunistic airdrops if deployer is still unfunded
  if (bals.deployer < 2 * LAMPORTS_PER_SOL) {
    for (const solAmt of [2, 1]) {
      try {
        console.log(`Attempting devnet airdrop of ${solAmt} SOL...`);
        const sig = await conn.requestAirdrop(
          deployer.publicKey,
          solAmt * LAMPORTS_PER_SOL
        );
        const latest = await conn.getLatestBlockhash();
        await conn.confirmTransaction({ signature: sig, ...latest }, "confirmed");
        console.log(`Airdrop succeeded: ${sig}`);
        break;
      } catch (err: any) {
        console.warn(`Airdrop ${solAmt} SOL skipped/rate-limited: ${err?.message ?? err}`);
      }
    }
    bals = await getBalances();
  }

  // Top up quoter and keeper to 0.5 SOL each if deployer has enough balance
  if (bals.deployer >= 2 * LAMPORTS_PER_SOL) {
    const tx = new Transaction();
    let needsSend = false;
    if (bals.quoter < targetSubWalletLamports) {
      tx.add(
        SystemProgram.transfer({
          fromPubkey: deployer.publicKey,
          toPubkey: quoter.publicKey,
          lamports: targetSubWalletLamports - bals.quoter,
        })
      );
      needsSend = true;
    }
    if (bals.keeper < targetSubWalletLamports) {
      tx.add(
        SystemProgram.transfer({
          fromPubkey: deployer.publicKey,
          toPubkey: keeper.publicKey,
          lamports: targetSubWalletLamports - bals.keeper,
        })
      );
      needsSend = true;
    }
    if (needsSend) {
      const sig = await withRetry("fundQuoterAndKeeper", () =>
        sendAndConfirmTransaction(conn, tx, [deployer])
      );
      console.log(`Funded quoter & keeper (0.5 SOL target each): ${sig}`);
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
