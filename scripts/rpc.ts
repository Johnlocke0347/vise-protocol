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
