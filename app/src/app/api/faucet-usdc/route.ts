import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair, PublicKey, Transaction } from "@solana/web3.js";
import {
  TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  createMintToInstruction,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { NextRequest, NextResponse } from "next/server";
import devnetMarkets from "@/data/devnet_markets.json";

export const dynamic = "force-dynamic";

const ALLOWED_DEVNET_USDC_MINT = "3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno";
const FAUCET_AMOUNT_UI = 1_000;
const FAUCET_AMOUNT_RAW = BigInt(FAUCET_AMOUNT_UI) * 1_000_000n;

// Simple per-instance in-memory rate limits
const WALLET_COOLDOWN_MS = 60_000; // 1 request per wallet / 60s
const IP_WINDOW_MS = 3_600_000; // 10 requests per IP / hour
const IP_MAX_REQUESTS = 10;

const walletLastMint = new Map<string, number>();
const ipRequestTimestamps = new Map<string, number[]>();

const BASE58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

function decodeBase58(input: string): Uint8Array {
  const bytes = [0];
  for (let i = 0; i < input.length; i++) {
    const c = BASE58_ALPHABET.indexOf(input[i]);
    if (c < 0) {
      throw new Error("Invalid base58 character in mint authority keypair");
    }
    let carry = c;
    for (let j = 0; j < bytes.length; j++) {
      carry += bytes[j] * 58;
      bytes[j] = carry & 0xff;
      carry >>= 8;
    }
    while (carry > 0) {
      bytes.push(carry & 0xff);
      carry >>= 8;
    }
  }
  for (let i = 0; i < input.length && input[i] === "1"; i++) {
    bytes.push(0);
  }
  return Uint8Array.from(bytes.reverse());
}

function loadLocalDevEnvIfNeeded() {
  if (process.env.NODE_ENV === "production") return;
  if (process.env.DEVNET_RPC_URL || process.env.HELIUS_API_KEY) return;
  try {
    const parentEnv = path.resolve(process.cwd(), "..", ".env");
    if (fs.existsSync(parentEnv)) {
      const content = fs.readFileSync(parentEnv, "utf-8");
      for (const line of content.split(/\r?\n/)) {
        const trimmed = line.trim();
        if (!trimmed || trimmed.startsWith("#")) continue;
        const eq = trimmed.indexOf("=");
        if (eq > 0) {
          const k = trimmed.slice(0, eq).trim();
          const v = trimmed.slice(eq + 1).trim();
          if (!process.env[k]) process.env[k] = v;
        }
      }
    }
  } catch {
    // Ignore missing parent .env in isolated environments
  }
}

function resolveDevnetRpcUrl(): string {
  loadLocalDevEnvIfNeeded();
  const explicit = process.env.DEVNET_RPC_URL?.trim();
  if (explicit) {
    if (explicit.toLowerCase().includes("mainnet")) {
      throw new Error("Refusing to run Test USDC faucet against a mainnet RPC endpoint");
    }
    return explicit;
  }
  const helius = process.env.HELIUS_API_KEY?.trim();
  if (helius) {
    return `https://devnet.helius-rpc.com/?api-key=${helius}`;
  }
  return "https://api.devnet.solana.com";
}

function loadMintAuthorityKeypair(): Keypair {
  const rawEnv = process.env.TEST_USDC_MINT_AUTHORITY_KEYPAIR?.trim();
  if (rawEnv) {
    if (rawEnv.startsWith("[")) {
      const arr = JSON.parse(rawEnv);
      return Keypair.fromSecretKey(Uint8Array.from(arr));
    }
    return Keypair.fromSecretKey(decodeBase58(rawEnv));
  }

  // Local dev fallback ONLY (never active in production/Vercel builds)
  if (process.env.NODE_ENV !== "production") {
    const localDeployerPath = path.resolve(process.cwd(), "..", "keypairs", "deployer.json");
    if (fs.existsSync(localDeployerPath)) {
      const arr = JSON.parse(fs.readFileSync(localDeployerPath, "utf-8"));
      return Keypair.fromSecretKey(Uint8Array.from(arr));
    }
  }

  throw new Error(
    "Devnet Test USDC faucet mint authority is not configured (set TEST_USDC_MINT_AUTHORITY_KEYPAIR)"
  );
}

async function confirmHttp(conn: Connection, signature: string, timeoutMs = 30_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const res = await conn.getSignatureStatuses([signature], { searchTransactionHistory: true });
    const st = res?.value?.[0];
    if (st) {
      if (st.err) throw new Error(`Faucet tx failed on-chain: ${JSON.stringify(st.err)}`);
      if (st.confirmationStatus === "confirmed" || st.confirmationStatus === "finalized") {
        return;
      }
    }
    await new Promise((r) => setTimeout(r, 600));
  }
  throw new Error(`Faucet tx confirmation timed out (${signature})`);
}

export async function POST(req: NextRequest) {
  try {
    const body = await req.json().catch(() => null);
    const recipientStr = typeof body?.recipient === "string" ? body.recipient.trim() : "";
    if (!recipientStr) {
      return NextResponse.json({ error: "Missing recipient Solana public key" }, { status: 400 });
    }

    let recipientPk: PublicKey;
    try {
      recipientPk = new PublicKey(recipientStr);
    } catch {
      return NextResponse.json({ error: "Invalid Solana recipient public key" }, { status: 400 });
    }

    // Strict Devnet mint guard
    const configuredMint = devnetMarkets.collateral.usdcMint;
    if (configuredMint !== ALLOWED_DEVNET_USDC_MINT || devnetMarkets.cluster !== "devnet") {
      return NextResponse.json(
        { error: "Faucet mint guard tripped: only configured Devnet Test USDC mint is permitted" },
        { status: 403 }
      );
    }

    // Rate limiting: 1/60s per wallet, 10/hour per IP
    const now = Date.now();
    const walletKey = recipientPk.toBase58();
    const lastWalletHit = walletLastMint.get(walletKey);
    if (lastWalletHit && now - lastWalletHit < WALLET_COOLDOWN_MS) {
      const waitSecs = Math.ceil((WALLET_COOLDOWN_MS - (now - lastWalletHit)) / 1000);
      return NextResponse.json(
        { error: `Wallet faucet rate limit: please wait ${waitSecs}s before requesting again.` },
        { status: 429 }
      );
    }

    const clientIp =
      req.headers.get("x-forwarded-for")?.split(",")[0]?.trim() ||
      req.headers.get("x-real-ip")?.trim() ||
      "local";
    const recentIpHits = (ipRequestTimestamps.get(clientIp) ?? []).filter(
      (ts) => now - ts < IP_WINDOW_MS
    );
    if (recentIpHits.length >= IP_MAX_REQUESTS) {
      return NextResponse.json(
        { error: "IP rate limit exceeded (max 10 Devnet faucet requests per hour)." },
        { status: 429 }
      );
    }

    const rpcUrl = resolveDevnetRpcUrl();
    const mintAuthority = loadMintAuthorityKeypair();
    const mintPk = new PublicKey(ALLOWED_DEVNET_USDC_MINT);
    const conn = new Connection(rpcUrl, "confirmed");

    const recipientAta = getAssociatedTokenAddressSync(
      mintPk,
      recipientPk,
      true,
      TOKEN_PROGRAM_ID
    );

    const tx = new Transaction().add(
      createAssociatedTokenAccountIdempotentInstruction(
        mintAuthority.publicKey,
        recipientAta,
        recipientPk,
        mintPk,
        TOKEN_PROGRAM_ID
      ),
      createMintToInstruction(
        mintPk,
        recipientAta,
        mintAuthority.publicKey,
        FAUCET_AMOUNT_RAW,
        [],
        TOKEN_PROGRAM_ID
      )
    );

    const latest = await conn.getLatestBlockhash("confirmed");
    tx.recentBlockhash = latest.blockhash;
    tx.feePayer = mintAuthority.publicKey;
    tx.sign(mintAuthority);

    const signature = await conn.sendRawTransaction(tx.serialize(), {
      skipPreflight: false,
      preflightCommitment: "confirmed",
    });
    await confirmHttp(conn, signature);

    // Record rate-limit timestamps only after successful mint
    walletLastMint.set(walletKey, now);
    ipRequestTimestamps.set(clientIp, [...recentIpHits, now]);

    return NextResponse.json({
      ok: true,
      signature,
      amountUi: FAUCET_AMOUNT_UI,
      usdcMint: ALLOWED_DEVNET_USDC_MINT,
      explorerUrl: `https://solscan.io/tx/${signature}?cluster=devnet`,
    });
  } catch (err: any) {
    const msg = err?.message ?? "Devnet Test USDC faucet error";
    const status = msg.includes("not configured") ? 503 : 500;
    return NextResponse.json({ error: msg }, { status });
  }
}
