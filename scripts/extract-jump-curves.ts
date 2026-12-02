import * as fs from "fs";
import * as path from "path";
import {
  BPS_POWER,
  HOURS_IN_YEAR,
  RATE_POWER,
  SOL_CUSTODY,
  USDC_CUSTODY,
  computeHourlyBorrowRate,
  divCeil,
  parseCustodyBytes,
} from "./verify-and-cache-mainnet";

interface CurvePoint {
  utilizationPct: number;
  annualizedAprPct: number;
  hourlyBorrowPct: number;
}

function buildJumpCurveProfile(
  key: "sol" | "usdc",
  scopeLabel: string,
  custodyPubkey: string,
  fixtureFilename: string
) {
  const fixturePath = path.resolve(__dirname, "..", "data", "fixtures", fixtureFilename);
  const buf = fs.readFileSync(fixturePath);
  const parsed = parseCustodyBytes(buf);
  const { hourlyRate, utilRate } = computeHourlyBorrowRate(parsed);

  const minRateBps = Number(parsed.minRateBps);
  const targetRateBps = Number(parsed.targetRateBps);
  const maxRateBps = Number(parsed.maxRateBps);
  const targetUtilScaled = parsed.targetUtilizationRate;
  const targetUtilPct = (Number(targetUtilScaled) / Number(RATE_POWER)) * 100;

  const evalAprAtUtilPct = (uPct: number): CurvePoint => {
    const uScaled = BigInt(Math.round((uPct / 100) * Number(RATE_POWER)));
    let yearlyRate: bigint;
    if (uScaled <= targetUtilScaled) {
      const slope =
        targetUtilScaled > 0n
          ? divCeil((parsed.targetRateBps - parsed.minRateBps) * uScaled, targetUtilScaled)
          : 0n;
      yearlyRate = ((slope + parsed.minRateBps) * RATE_POWER) / BPS_POWER;
    } else {
      const rateDiff = parsed.maxRateBps - parsed.targetRateBps;
      const utilDiff = uScaled - targetUtilScaled;
      const denom = RATE_POWER - targetUtilScaled;
      yearlyRate = ((divCeil(rateDiff * utilDiff, denom) + parsed.targetRateBps) * RATE_POWER) / BPS_POWER;
    }
    const hRate = yearlyRate / HOURS_IN_YEAR;
    const hourlyBorrowPct = (Number(hRate) / Number(RATE_POWER)) * 100;
    const annualizedAprPct = hourlyBorrowPct * Number(HOURS_IN_YEAR);
    return {
      utilizationPct: Number(uPct.toFixed(2)),
      annualizedAprPct: Number(annualizedAprPct.toFixed(4)),
      hourlyBorrowPct: Number(hourlyBorrowPct.toFixed(6)),
    };
  };

  // Sample every 2% + exact kink + 100%
  const utilSet = new Set<number>();
  for (let u = 0; u <= 100; u += 2) utilSet.add(u);
  utilSet.add(Number(targetUtilPct.toFixed(2)));
  const sortedUtils = Array.from(utilSet).sort((a, b) => a - b);
  const curvePoints = sortedUtils.map(evalAprAtUtilPct);

  const fixtureUtilPct = (Number(utilRate) / Number(RATE_POWER)) * 100;
  const fixtureHourlyPct = (Number(hourlyRate) / Number(RATE_POWER)) * 100;
  const fixtureAprPct = fixtureHourlyPct * Number(HOURS_IN_YEAR);

  return {
    key,
    scopeLabel,
    custodyPubkey,
    fixtureSource: `data/fixtures/${fixtureFilename}`,
    verifiedOffsets: {
      minRateBps: 352,
      maxRateBps: 360,
      targetRateBps: 368,
      targetUtilizationRate: 376,
    },
    jumpRateState: {
      minRateBps,
      targetRateBps,
      maxRateBps,
      targetUtilizationRateRaw: targetUtilScaled.toString(),
      targetUtilizationPct: Number(targetUtilPct.toFixed(2)),
      minAprPct: Number((minRateBps / 100).toFixed(2)),
      targetAprPct: Number((targetRateBps / 100).toFixed(2)),
      maxAprPct: Number((maxRateBps / 100).toFixed(2)),
    },
    fixtureSnapshot: {
      utilizationPct: Number(fixtureUtilPct.toFixed(4)),
      annualizedAprPct: Number(fixtureAprPct.toFixed(4)),
      hourlyBorrowPct: Number(fixtureHourlyPct.toFixed(6)),
      lastUpdate: Number(parsed.lastUpdate),
    },
    curvePoints,
  };
}

function main() {
  const sol = buildJumpCurveProfile(
    "sol",
    "SOL-collateral longs",
    SOL_CUSTODY.toBase58(),
    "sol_custody_mainnet.bin"
  );
  const usdc = buildJumpCurveProfile(
    "usdc",
    "USDC-collateral shorts",
    USDC_CUSTODY.toBase58(),
    "usdc_custody_mainnet.bin"
  );

  const payload = {
    generatedAtIso: new Date().toISOString(),
    source: "Verified mainnet Jupiter Perps Custody fixtures (PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu)",
    custodies: { sol, usdc },
  };

  const outPath = path.resolve(__dirname, "..", "app", "src", "data", "jump_rate_curves.json");
  fs.writeFileSync(outPath, JSON.stringify(payload, null, 2));
  console.log("Generated", outPath);
  console.log("SOL JumpRateState:", JSON.stringify(sol.jumpRateState));
  console.log("USDC JumpRateState:", JSON.stringify(usdc.jumpRateState));
}

main();
