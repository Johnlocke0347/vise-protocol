import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair, SystemProgram, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import { createMint } from "@solana/spl-token";

// Devnet-only: generates keypairs/faucet-authority.json (if absent), funds it, creates a fresh 6-dec Test USDC mint.
async function main() {
  const root = path.resolve(__dirname, "..");
  const conn = new Connection(process.env.DEVNET_RPC_URL || "https://api.devnet.solana.com", "confirmed");
  const load = (f: string) => Keypair.fromSecretKey(Uint8Array.from(JSON.parse(fs.readFileSync(path.join(root, "keypairs", f), "utf-8"))));
  const deployer = load("deployer.json");
  const fa = path.join(root, "keypairs", "faucet-authority.json");
  if (!fs.existsSync(fa)) fs.writeFileSync(fa, JSON.stringify(Array.from(Keypair.generate().secretKey)), { mode: 0o600 });
  const auth = load("faucet-authority.json");
  const bal = await conn.getBalance(auth.publicKey);
  if (bal < 0.1e9) {
    await sendAndConfirmTransaction(conn, new Transaction().add(SystemProgram.transfer({ fromPubkey: deployer.publicKey, toPubkey: auth.publicKey, lamports: 0.15e9 })), [deployer]);
  }
  const mint = await createMint(conn, deployer, auth.publicKey, null, 6);
  console.log("AUTHORITY", auth.publicKey.toBase58());
  console.log("NEWMINT", mint.toBase58());
}
main().catch((e) => { console.error(String(e.message).slice(0, 200)); process.exit(1); });
