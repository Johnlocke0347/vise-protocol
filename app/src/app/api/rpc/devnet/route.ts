import * as fs from "fs";
import * as path from "path";
import { NextRequest, NextResponse } from "next/server";

export const dynamic = "force-dynamic";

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
  return "https://api.devnet.solana.com";
}

export async function POST(req: NextRequest) {
  try {
    const body = await req.text();
    const upstream = await fetch(getDevnetUpstreamUrl(), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body,
      cache: "no-store",
    });
    const text = await upstream.text();
    return new NextResponse(text, {
      status: upstream.status,
      headers: { "Content-Type": "application/json" },
    });
  } catch (err: any) {
    return NextResponse.json(
      {
        jsonrpc: "2.0",
        error: { code: -32603, message: err?.message ?? "RPC proxy error" },
        id: null,
      },
      { status: 502 }
    );
  }
}
