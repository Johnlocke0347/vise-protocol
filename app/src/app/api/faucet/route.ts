import * as fs from "fs";
import * as path from "path";
import * as dotenv from "dotenv";
import { Connection, Keypair, PublicKey, Transaction, sendAndConfirmTransaction } from "@solana/web3.js";
import {
  createAssociatedTokenAccountIdempotentInstruction,
  createMintToInstruction,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { NextRequest, NextResponse } from "next/server";

dotenv.config({ path: path.resolve(process.cwd(), "..", ".env") });

function getDevnetUrl(): string {
  if (process.env.DEVNET_RPC_URL?.trim()) {
    return process.env.DEVNET_RPC_URL.trim();
  }
  if (process.env.HELIUS_API_KEY?.trim()) {
    return `https://devnet.helius-rpc.com/?api-key=${process.env.HELIUS_API_KEY.trim()}`;
  }
  return "https://api.devnet.solana.com";
}

export async function POST(req: NextRequest) {
  try {
    const { recipient, amountUsdc = 1000 } = await req.json();
    const recipientPk = new PublicKey(recipient);
    const cappedUsdc = Math.min(5000, Math.max(10, Number(amountUsdc)));

    const keypairsDir = path.resolve(process.cwd(), "..", "keypairs");
    const deployerPath = path.join(keypairsDir, "deployer.json");
    const mintPath = path.join(keypairsDir, "devnet-usdc-mint.json");
    if (!fs.existsSync(deployerPath) || !fs.existsSync(mintPath)) {
      return NextResponse.json(
        { error: "Local devnet test-mint authority keypair not available on this host" },
        { status: 503 }
      );
    }

    const deployer = Keypair.fromSecretKey(
      Uint8Array.from(JSON.parse(fs.readFileSync(deployerPath, "utf-8")))
    );
    const mintPk = Keypair.fromSecretKey(
      Uint8Array.from(JSON.parse(fs.readFileSync(mintPath, "utf-8")))
    ).publicKey;

    const conn = new Connection(getDevnetUrl(), "confirmed");
    const ata = getAssociatedTokenAddressSync(mintPk, recipientPk, true);
    const tx = new Transaction().add(
      createAssociatedTokenAccountIdempotentInstruction(
        deployer.publicKey,
        ata,
        recipientPk,
        mintPk
      ),
      createMintToInstruction(
        mintPk,
        ata,
        deployer.publicKey,
        BigInt(Math.round(cappedUsdc * 1_000_000))
      )
    );
    const signature = await sendAndConfirmTransaction(conn, tx, [deployer]);
    return NextResponse.json({ ok: true, signature, amountUsdc: cappedUsdc, usdcMint: mintPk.toBase58() });
  } catch (err: any) {
    return NextResponse.json({ error: err?.message ?? "Faucet error" }, { status: 500 });
  }
}
