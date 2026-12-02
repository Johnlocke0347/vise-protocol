import * as fs from "fs";
import * as path from "path";
import { Connection, Keypair } from "@solana/web3.js";
import * as dotenv from "dotenv";

dotenv.config({ path: path.resolve(__dirname, "..", ".env") });

export type ClusterKind = "mainnet-beta" | "devnet";

/**
 * Resolves RPC URL preferring .env overrides / HELIUS_API_KEY without ever logging secrets.
 */
export function resolveRpcUrl(cluster: ClusterKind): string {
  const heliusKey = process.env.HELIUS_API_KEY?.trim();
  if (cluster === "mainnet-beta") {
    if (process.env.MAINNET_RPC_URL?.trim()) {
      return process.env.MAINNET_RPC_URL.trim();
    }
    if (heliusKey) {
      return `https://mainnet.helius-rpc.com/?api-key=${heliusKey}`;
    }
    return "https://api.mainnet-beta.solana.com";
  } else {
    if (process.env.DEVNET_RPC_URL?.trim()) {
      return process.env.DEVNET_RPC_URL.trim();
    }
    if (heliusKey) {
      return `https://devnet.helius-rpc.com/?api-key=${heliusKey}`;
    }
    return "https://api.devnet.solana.com";
  }
}

export function createConnection(cluster: ClusterKind): Connection {
  return new Connection(resolveRpcUrl(cluster), {
    commitment: "confirmed",
    disableRetryOnRateLimit: false,
  });
}

export async function withRetry<T>(
  label: string,
  fn: () => Promise<T>,
  maxAttempts = 6,
  baseDelayMs = 600
): Promise<T> {
  let lastErr: unknown;
  for (let attempt = 1; attempt <= maxAttempts; attempt++) {
    try {
      return await fn();
    } catch (err) {
      lastErr = err;
      if (attempt === maxAttempts) break;
      const jitter = Math.floor(Math.random() * 250);
      const waitMs = baseDelayMs * Math.pow(2, attempt - 1) + jitter;
      console.warn(
        `[rpc-retry] ${label} failed (attempt ${attempt}/${maxAttempts}), retrying in ${waitMs}ms...`
      );
      await new Promise((res) => setTimeout(res, waitMs));
    }
  }
  throw lastErr;
}

export function loadKeypair(name: "deployer" | "quoter" | "keeper"): Keypair {
  const kpPath = path.resolve(__dirname, "..", "keypairs", `${name}.json`);
  const raw = JSON.parse(fs.readFileSync(kpPath, "utf-8"));
  return Keypair.fromSecretKey(Uint8Array.from(raw));
}

/**
 * Loads the dedicated Devnet Test USDC mint authority keypair from
 * `MINT_AUTHORITY_KEYPAIR_PATH` (default: `keypairs/faucet-authority.json`).
 * Never falls back to `deployer.json` and never logs key material.
 */
export function loadMintAuthorityKeypair(): Keypair {
  const repoRoot = path.resolve(__dirname, "..");
  const envPath = process.env.MINT_AUTHORITY_KEYPAIR_PATH?.trim();
  const kpPath = envPath
    ? path.isAbsolute(envPath)
      ? envPath
      : path.resolve(repoRoot, envPath)
    : path.resolve(repoRoot, "keypairs", "faucet-authority.json");

  if (!fs.existsSync(kpPath)) {
    throw new Error(
      `Mint authority keypair not found at ${kpPath}. Set MINT_AUTHORITY_KEYPAIR_PATH or create keypairs/faucet-authority.json and run spl-token authorize.`
    );
  }
  const raw = JSON.parse(fs.readFileSync(kpPath, "utf-8"));
  return Keypair.fromSecretKey(Uint8Array.from(raw));
}
