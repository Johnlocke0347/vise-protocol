import * as fs from "fs";
import * as path from "path";
import { PublicKey, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import {
  createAssociatedTokenAccountIdempotentInstruction,
  createMintToInstruction,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { createConnection, loadMintAuthorityKeypair, withRetry } from "./rpc";

export async function mintDevnetTestUsdcTo(recipient: PublicKey, amountUsdc = 2_500): Promise<string> {
  const conn = createConnection("devnet");
  const mintAuthority = loadMintAuthorityKeypair();
  const manifestPath = path.resolve(__dirname, "..", "data", "devnet_markets.json");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf-8"));
  const mintPubkey = new PublicKey(manifest.collateral.usdcMint);

  const recipientAta = getAssociatedTokenAddressSync(mintPubkey, recipient, true);
  const rawAmt = BigInt(Math.round(amountUsdc * 1_000_000));
  const tx = new Transaction().add(
    createAssociatedTokenAccountIdempotentInstruction(
      mintAuthority.publicKey,
      recipientAta,
      recipient,
      mintPubkey
    ),
    createMintToInstruction(mintPubkey, recipientAta, mintAuthority.publicKey, rawAmt)
  );
  return await withRetry("mintDevnetTestUsdcTo", () =>
    sendAndConfirmTransaction(conn, tx, [mintAuthority])
  );
}

async function main() {
  const target = process.argv[2];
  const amt = process.argv[3] ? Number(process.argv[3]) : 2_500;
  if (!target) {
    throw new Error("Usage: pnpm faucet <WALLET_PUBKEY> [AMOUNT_USDC]");
  }
  const sig = await mintDevnetTestUsdcTo(new PublicKey(target), amt);
  console.log(`Minted ${amt} Devnet Test USDC to ${target}: ${sig}`);
}

if (require.main === module) {
  main()
    .then(() => process.exit(0))
    .catch((err) => {
      console.error(err);
      process.exit(1);
    });
}
