import * as path from "path";
import * as dotenv from "dotenv";
import { NextRequest, NextResponse } from "next/server";

dotenv.config({ path: path.resolve(process.cwd(), "..", ".env") });

function getDevnetUpstreamUrl(): string {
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
      { jsonrpc: "2.0", error: { code: -32603, message: err?.message ?? "RPC proxy error" }, id: null },
      { status: 502 }
    );
  }
}
