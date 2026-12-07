import * as fs from "fs";
import * as path from "path";
import { NextRequest, NextResponse } from "next/server";

export const dynamic = "force-dynamic";

const PUBLIC_DEVNET_RPC = "https://api.devnet.solana.com";
const RETRY_DELAY_MS = 250;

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
    // Ignore missing parent .env in serverless builds
  }
}

function getDevnetUpstreamUrl(): string {
  loadLocalDevEnvIfNeeded();
  if (process.env.DEVNET_RPC_URL?.trim()) {
    return process.env.DEVNET_RPC_URL.trim();
  }
  if (process.env.HELIUS_API_KEY?.trim()) {
    return `https://devnet.helius-rpc.com/?api-key=${process.env.HELIUS_API_KEY.trim()}`;
  }
  return PUBLIC_DEVNET_RPC;
}

function redactRpcUrl(rawUrl: string): string {
  try {
    const u = new URL(rawUrl);
    return `${u.protocol}//${u.host}${u.pathname}`;
  } catch {
    return "devnet-rpc";
  }
}

function isRetryableStatus(status: number): boolean {
  return status === 429 || status >= 500;
}

async function sleep(ms: number): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, ms));
}

async function forwardRpc(
  url: string,
  body: string
): Promise<{ status: number; text: string }> {
  const upstream = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body,
    cache: "no-store",
  });
  const text = await upstream.text();
  return { status: upstream.status, text };
}

export async function POST(req: NextRequest) {
  let body: string;
  try {
    body = await req.text();
  } catch {
    return NextResponse.json(
      {
        jsonrpc: "2.0",
        error: { code: -32700, message: "Invalid RPC request body" },
        id: null,
      },
      { status: 400 }
    );
  }

  const primaryUrl = getDevnetUpstreamUrl();
  const primaryLabel = redactRpcUrl(primaryUrl);
  let lastHttpResponse: { status: number; text: string } | null = null;

  // Attempt 1 (primary)
  try {
    const res1 = await forwardRpc(primaryUrl, body);
    if (!isRetryableStatus(res1.status)) {
      return new NextResponse(res1.text, {
        status: res1.status,
        headers: { "Content-Type": "application/json" },
      });
    }
    lastHttpResponse = res1;
    console.warn(`[rpc/devnet] primary (${primaryLabel}) returned HTTP ${res1.status}; retrying in ${RETRY_DELAY_MS}ms`);
  } catch (err: any) {
    console.warn(`[rpc/devnet] primary (${primaryLabel}) threw ${err?.name ?? "Error"}; retrying in ${RETRY_DELAY_MS}ms`);
  }

  // Attempt 2 (retry primary once after 250ms)
  await sleep(RETRY_DELAY_MS);
  try {
    const res2 = await forwardRpc(primaryUrl, body);
    if (!isRetryableStatus(res2.status)) {
      return new NextResponse(res2.text, {
        status: res2.status,
        headers: { "Content-Type": "application/json" },
      });
    }
    lastHttpResponse = res2;
    console.warn(`[rpc/devnet] primary (${primaryLabel}) retry returned HTTP ${res2.status}`);
  } catch (err: any) {
    console.warn(`[rpc/devnet] primary (${primaryLabel}) retry threw ${err?.name ?? "Error"}`);
  }

  // Attempt 3 (fallback to public Solana Devnet RPC if primary differed)
  if (primaryUrl !== PUBLIC_DEVNET_RPC) {
    console.warn(`[rpc/devnet] falling back to ${PUBLIC_DEVNET_RPC}`);
    try {
      const fb = await forwardRpc(PUBLIC_DEVNET_RPC, body);
      if (isRetryableStatus(fb.status)) {
        console.warn(`[rpc/devnet] fallback (${PUBLIC_DEVNET_RPC}) returned HTTP ${fb.status}`);
      }
      return new NextResponse(fb.text, {
        status: fb.status,
        headers: { "Content-Type": "application/json" },
      });
    } catch (err: any) {
      console.warn(`[rpc/devnet] fallback (${PUBLIC_DEVNET_RPC}) threw ${err?.name ?? "Error"}`);
    }
  }

  if (lastHttpResponse) {
    return new NextResponse(lastHttpResponse.text, {
      status: lastHttpResponse.status,
      headers: { "Content-Type": "application/json" },
    });
  }

  return NextResponse.json(
    {
      jsonrpc: "2.0",
      error: { code: -32603, message: "Devnet RPC upstream unavailable" },
      id: null,
    },
    { status: 502 }
  );
}
