import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair, PublicKey, SystemProgram, Transaction } from "@solana/web3.js";
import {
  TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  createMintToInstruction,
  getAccount,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { NextRequest, NextResponse } from "next/server";
import devnetMarkets from "@/data/devnet_markets.json";

export const dynamic = "force-dynamic";

const ALLOWED_DEVNET_USDC_MINT = "3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno";
const MAINNET_GENESIS_HASH = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const FAUCET_AMOUNT_UI = 1_000;
const FAUCET_AMOUNT_RAW = BigInt(FAUCET_AMOUNT_UI) * 1_000_000n;

// Conditional Devnet SOL gas drip for fresh 0-SOL wallets
const SOL_DRIP_THRESHOLD_LAMPORTS = 10_000_000; // 0.01 SOL
const SOL_DRIP_AMOUNT_LAMPORTS = 25_000_000; // 0.025 SOL (covers full Atomic Mint-Match + Token-2022 ATA rent)
const AUTHORITY_MIN_RESERVE_LAMPORTS = 500_000_000; // 0.5 SOL minimum authority reserve

// Per-instance in-memory rate limits (complemented by stateless on-chain >= 1,000 balance guard)
const WALLET_COOLDOWN_MS = 60_000; // 1 request per wallet / 60s
const IP_WINDOW_MS = 3_600_000; // 10 requests per IP / hour
const IP_MAX_REQUESTS = 10;

const walletLastMint = new Map<string, number>();
const ipRequestTimestamps = new Map<string, number[]>();
const verifiedNonMainnetRpcUrls = new Set<string>();

const BASE58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

function decodeBase58(input: string): Uint8Array {
  const bytes = [0];
  for (let i = 0; i < input.length; i++) {
    const c = BASE58_ALPHABET.indexOf(input[i]);
    if (c < 0) {
      throw new Error("Invalid mint authority keypair encoding");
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

function parseKeypairSecretSafely(raw: string): Keypair {
  try {
    if (raw.startsWith("[")) {
      const arr = JSON.parse(raw);
      return Keypair.fromSecretKey(Uint8Array.from(arr));
    }
    return Keypair.fromSecretKey(decodeBase58(raw));
  } catch {
    // Never include secret bytes or raw env string in thrown errors or logs
    throw new Error("Invalid TEST_USDC_MINT_AUTHORITY_KEYPAIR format");
  }
}

/**
 * Loads the dedicated Devnet Test USDC mint authority keypair:
 * - Production / Vercel: strictly `process.env.TEST_USDC_MINT_AUTHORITY_KEYPAIR`
 * - Local dev only (`NODE_ENV !== "production"`): falls back to `MINT_AUTHORITY_KEYPAIR_PATH`
 *   (default `../keypairs/faucet-authority.json`). Never reads `deployer.json` and never logs key material.
 */
function loadMintAuthorityKeypair(): Keypair {
  const rawEnv = process.env.TEST_USDC_MINT_AUTHORITY_KEYPAIR?.trim();
  if (rawEnv) {
    return parseKeypairSecretSafely(rawEnv);
  }

  if (process.env.NODE_ENV !== "production") {
    const repoRoot = path.resolve(process.cwd(), "..");
    const customPath = process.env.MINT_AUTHORITY_KEYPAIR_PATH?.trim();
    const candidatePath = customPath
      ? path.isAbsolute(customPath)
        ? customPath
        : path.resolve(repoRoot, customPath)
      : path.resolve(repoRoot, "keypairs", "faucet-authority.json");

    if (path.basename(candidatePath) === "deployer.json") {
      throw new Error("Refusing to use deployer.json as Test USDC faucet mint authority");
    }
    if (fs.existsSync(candidatePath)) {
      return parseKeypairSecretSafely(fs.readFileSync(candidatePath, "utf-8").trim());
    }
  }

  throw new Error(
    "Devnet Test USDC faucet mint authority is not configured (set TEST_USDC_MINT_AUTHORITY_KEYPAIR to your faucet-authority keypair)"
  );
}

async function assertNotMainnetCluster(conn: Connection, rpcUrl: string): Promise<void> {
  if (verifiedNonMainnetRpcUrls.has(rpcUrl)) return;
  const genesisHash = await conn.getGenesisHash();
  if (genesisHash === MAINNET_GENESIS_HASH) {
    throw new Error("Refusing to run Test USDC faucet against Solana mainnet-beta");
  }
  verifiedNonMainnetRpcUrls.add(rpcUrl);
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

    // Strict Devnet mint & cluster guard
    const configuredMint = devnetMarkets.collateral.usdcMint;
    if (configuredMint !== ALLOWED_DEVNET_USDC_MINT || devnetMarkets.cluster !== "devnet") {
      return NextResponse.json(
        { error: "Faucet mint guard tripped: only configured Devnet Test USDC mint is permitted" },
        { status: 403 }
      );
    }

    // In-memory rate limits: 1/60s per wallet, 10/hour per IP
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
    const conn = new Connection(rpcUrl, "confirmed");
    await assertNotMainnetCluster(conn, rpcUrl);

    const mintPk = new PublicKey(ALLOWED_DEVNET_USDC_MINT);
    const recipientAta = getAssociatedTokenAddressSync(
      mintPk,
      recipientPk,
      true,
      TOKEN_PROGRAM_ID
    );

    // Stateless on-chain guard: refuse if the wallet's Test USDC ATA already holds >= 1,000 Test USDC
    let existingBalance = 0n;
    try {
      const ataInfo = await getAccount(conn, recipientAta, "confirmed", TOKEN_PROGRAM_ID);
      existingBalance = ataInfo.amount;
    } catch {
      existingBalance = 0n;
    }
    if (existingBalance >= FAUCET_AMOUNT_RAW) {
      return NextResponse.json(
        {
          error: `Wallet already holds ${(Number(existingBalance) / 1e6).toLocaleString("en-US", {
            maximumFractionDigits: 2,
          })} Devnet Test USDC (faucet refuses balances >= 1,000 Test USDC).`,
        },
        { status: 400 }
      );
    }

    const mintAuthority = loadMintAuthorityKeypair();

    // Conditional same-tx 0.025 Devnet SOL gas drip for fresh wallets (< 0.01 SOL)
    const solDripEnabled = process.env.FAUCET_SOL_DRIP_ENABLED !== "false";
    const [recipientLamports, authorityLamports] = await Promise.all([
      conn.getBalance(recipientPk, "confirmed"),
      conn.getBalance(mintAuthority.publicKey, "confirmed"),
    ]);

    let solDrippedLamports = 0;
    let solDripStatus:
      | "dripped"
      | "not_needed"
      | "disabled"
      | "skipped_low_authority_balance" = "not_needed";
    let solDripNote: string | null = null;

    const tx = new Transaction();

    if (recipientLamports < SOL_DRIP_THRESHOLD_LAMPORTS) {
      if (!solDripEnabled) {
        solDripStatus = "disabled";
        solDripNote =
          "Devnet SOL gas drip is disabled on this deployment; minted Test USDC only. Get Devnet SOL at https://faucet.solana.com.";
      } else if (authorityLamports < AUTHORITY_MIN_RESERVE_LAMPORTS) {
        solDripStatus = "skipped_low_authority_balance";
        solDripNote =
          "Devnet SOL gas drip skipped (faucet authority below 0.5 SOL reserve); minted Test USDC only. Get Devnet SOL at https://faucet.solana.com.";
      } else {
        tx.add(
          SystemProgram.transfer({
            fromPubkey: mintAuthority.publicKey,
            toPubkey: recipientPk,
            lamports: SOL_DRIP_AMOUNT_LAMPORTS,
          })
        );
        solDrippedLamports = SOL_DRIP_AMOUNT_LAMPORTS;
        solDripStatus = "dripped";
        solDripNote = "Included 0.025 Devnet SOL gas drip in the same transaction.";
      }
    }

    tx.add(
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
      solDrippedLamports,
      solDrippedUi: solDrippedLamports / 1e9,
      solDripStatus,
      solDripNote,
      explorerUrl: `https://solscan.io/tx/${signature}?cluster=devnet`,
    });
  } catch (err: any) {
    const msg =
      typeof err?.message === "string" && err.message.length > 0
        ? err.message
        : "Devnet Test USDC faucet error";
    const status = msg.includes("not configured")
      ? 503
      : msg.includes("Refusing")
      ? 403
      : 500;
    return NextResponse.json({ error: msg }, { status });
  }
}
