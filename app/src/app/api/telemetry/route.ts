import * as path from "path";
import * as dotenv from "dotenv";
import { Connection, PublicKey } from "@solana/web3.js";
import { NextResponse } from "next/server";
import fallbackTelemetry from "@/data/live_telemetry.json";

dotenv.config({ path: path.resolve(process.cwd(), "..", ".env") });

export const dynamic = "force-dynamic";

const SOL_CUSTODY = new PublicKey("7xS2gz2bTp3fwCC7knJvUWTEU9Tycczu6VhJYKgi1wdz");
const USDC_CUSTODY = new PublicKey("G18jKKXQwBbrHeiK3C9MRXhkHsLHf7XgCSisykV46EZa");
const RATE_POWER = 1_000_000_000n;
const BPS_POWER = 10_000n;
const HOURS_IN_YEAR = 8760n;

function divCeil(a: bigint, b: bigint): bigint {
  if (a === 0n) return 0n;
  return (a + b - 1n) / b;
}

function getMainnetUrl(): string {
  if (process.env.MAINNET_RPC_URL?.trim()) {
    return process.env.MAINNET_RPC_URL.trim();
  }
  if (process.env.HELIUS_API_KEY?.trim()) {
    return `https://mainnet.helius-rpc.com/?api-key=${process.env.HELIUS_API_KEY.trim()}`;
  }
  return "https://api.mainnet-beta.solana.com";
}

function decodeCustody(scopeLabel: string, pubkey: string, buf: Buffer, nowSec: number) {
  const ownedRaw = buf.readBigUInt64LE(222);
  const lockedRaw = buf.readBigUInt64LE(230);
  const cumRate = buf.readBigUInt64LE(262) | (buf.readBigUInt64LE(270) << 64n);
  const lastUpdate = buf.readBigInt64LE(278);
  const minBps = buf.readBigUInt64LE(352);
  const maxBps = buf.readBigUInt64LE(360);
  const targetBps = buf.readBigUInt64LE(368);
  const targetUtil = buf.readBigUInt64LE(376);
  const debt = buf.readBigUInt64LE(1004) | (buf.readBigUInt64LE(1012) << 64n);
  const accrued = buf.readBigUInt64LE(1020) | (buf.readBigUInt64LE(1028) << 64n);

  const netDebt = debt > accrued ? debt - accrued : 0n;
  const debtTokens = divCeil(netDebt, RATE_POWER);
  const owned = ownedRaw + debtTokens;
  const locked = lockedRaw + debtTokens;
  const utilRate = owned > 0n && locked > 0n ? (locked * RATE_POWER) / owned : 0n;

  let yearlyRate: bigint;
  if (utilRate <= targetUtil) {
    const slope = targetUtil > 0n ? divCeil((targetBps - minBps) * utilRate, targetUtil) : 0n;
    yearlyRate = ((slope + minBps) * RATE_POWER) / BPS_POWER;
  } else {
    const slope = divCeil((maxBps - targetBps) * (utilRate - targetUtil), RATE_POWER - targetUtil);
    yearlyRate = ((slope + targetBps) * RATE_POWER) / BPS_POWER;
  }
  const hourlyRate = yearlyRate / HOURS_IN_YEAR;
  const dt = BigInt(nowSec) > lastUpdate ? BigInt(nowSec) - lastUpdate : 0n;
  const extrap = owned > 0n && dt > 0n ? cumRate + divCeil(hourlyRate * dt, 3600n) : cumRate;

  const utilPct = (Number(utilRate) / Number(RATE_POWER)) * 100;
  const hourlyPct = (Number(hourlyRate) / Number(RATE_POWER)) * 100;
  const aprPct = hourlyPct * Number(HOURS_IN_YEAR);

  return {
    marketScopeLabel: scopeLabel,
    custody: pubkey,
    utilizationPct: Number(utilPct.toFixed(4)),
    hourlyBorrowPct: Number(hourlyPct.toFixed(6)),
    annualizedBorrowAprPct: Number(aprPct.toFixed(4)),
    cumulativeInterestRate: cumRate.toString(),
    extrapolatedCumulativeRateNow: extrap.toString(),
    lastUpdate: Number(lastUpdate),
    freshnessLagSecs: Math.max(0, nowSec - Number(lastUpdate)),
  };
}

export async function GET() {
  try {
    const conn = new Connection(getMainnetUrl(), "confirmed");
    const nowSec = Math.floor(Date.now() / 1000);
    const [solInfo, usdcInfo] = await conn.getMultipleAccountsInfo([SOL_CUSTODY, USDC_CUSTODY]);
    if (!solInfo?.data || !usdcInfo?.data) {
      throw new Error("Empty Custody response");
    }
    return NextResponse.json({
      fetchedAtUnix: nowSec,
      live: true,
      custodies: {
        sol: decodeCustody("SOL-collateral longs", SOL_CUSTODY.toBase58(), Buffer.from(solInfo.data), nowSec),
        usdc: decodeCustody("USDC-collateral shorts", USDC_CUSTODY.toBase58(), Buffer.from(usdcInfo.data), nowSec),
      },
    });
  } catch {
    return NextResponse.json({ ...fallbackTelemetry, live: false });
  }
}
