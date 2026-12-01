import * as fs from "fs";
import * as path from "path";
import { PublicKey, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import {
  createAssociatedTokenAccountIdempotentInstruction,
  createMintToInstruction,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { createConnection, loadKeypair, withRetry } from "./rpc";

export async function mintDevnetTestUsdcTo(recipient: PublicKey, amountUsdc = 2_500): Promise<string> {
  const conn = createConnection("devnet");
  const deployer = loadKeypair("deployer");
  const mintKpPath = path.resolve(__dirname, "..", "keypairs", "devnet-usdc-mint.json");
  const mintKp = JSON.parse(fs.readFileSync(mintKpPath, "utf-8"));
  const usdcMint = PublicKey.unique(); // placeholder overwritten below
  void usdcMint;
  const { Keypair } = await import("@solana/web3.js");
  const mintPubkey = Keypair.fromSecretKey(Uint8Array.from(mintKp)).publicKey;

  const recipientAta = getAssociatedTokenAddressSync(mintPubkey, recipient, true);
  const rawAmt = BigInt(Math.round(amountUsdc * 1_000_000));
  const tx = new Transaction().add(
    createAssociatedTokenAccountIdempotentInstruction(
      deployer.publicKey,
      recipientAta,
      recipient,
      mintPubkey
    ),
    createMintToInstruction(mintPubkey, recipientAta, deployer.publicKey, rawAmt)
  );
  return await withRetry("mintDevnetTestUsdcTo", () =>
    sendAndConfirmTransaction(conn, tx, [deployer])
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
