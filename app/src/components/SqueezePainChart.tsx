"use client";

import React, { useMemo, useState } from "react";
import historyJson from "@/data/sol_borrow_history_30d.json";

interface HourlyPoint {
  timestamp: number;
  isoUtc: string;
  cumulativeInterestRate: number;
  hourlyRateDelta: number;
  hourlyBorrowPct: number;
  annualizedBorrowAprPct: number;
}

export function SqueezePainChart({
  hedgedNotionalUsd = 10000,
  lockedLongPriceUsd = 0.25,
  rMaxUsd = 1.5,
}: {
  hedgedNotionalUsd?: number;
  lockedLongPriceUsd?: number;
  rMaxUsd?: number;
}) {
  const [mode, setMode] = useState<"mainnet30d" | "squeezePayoff">("mainnet30d");
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);

  const points = (historyJson.hourlyPoints as HourlyPoint[]) || [];
  const contracts = Math.max(1, Math.round(hedgedNotionalUsd / 100));

  const chartGeom = useMemo(() => {
    const w = 960;
    const h = 220;
    const padL = 52;
    const padR = 20;
    const padT = 16;
    const padB = 28;
    const plotW = w - padL - padR;
    const plotH = h - padT - padB;

    if (mode === "mainnet30d" && points.length > 1) {
      const minApr = 11.5;
      const maxApr = 16.0;
      const lockedApr = (lockedLongPriceUsd / 100) * (365 / 7) * 100;
      const toX = (i: number) => padL + (i / (points.length - 1)) * plotW;
      const toY = (apr: number) =>
        padT + plotH - ((Math.min(maxApr, Math.max(minApr, apr)) - minApr) / (maxApr - minApr)) * plotH;

      const dApr = points
        .map((p, i) => `${i === 0 ? "M" : "L"}${toX(i).toFixed(1)},${toY(p.annualizedBorrowAprPct).toFixed(1)}`)
        .join(" ");
      const yLocked = toY(lockedApr);

      return {
        w,
        h,
        padL,
        padR,
        padT,
        padB,
        plotW,
        plotH,
        dPrimary: dApr,
        dSecondary: `M${padL},${yLocked.toFixed(1)} L${w - padR},${yLocked.toFixed(1)}`,
        yTicks: [12, 13, 14, 15, 16].map((v) => ({ label: `${v}%`, y: toY(v) })),
        lockedApr,
        toX,
        toY,
      };
    } else {
      // Worked-example 7-day squeeze payoff curve across 0%..2.50% 7-day realized borrow fee ($0..$250 on $10k)
      const steps = 50;
      const maxFeeUsd = contracts * rMaxUsd * 1.65;
      const upfrontCost = contracts * lockedLongPriceUsd;
      const capDollar = contracts * rMaxUsd;

      const toX = (i: number) => padL + (i / steps) * plotW;
      const toY = (usd: number) => padT + plotH - (Math.min(maxFeeUsd, Math.max(0, usd)) / maxFeeUsd) * plotH;

      const unhedgedPts: string[] = [];
      const hedgedPts: string[] = [];
      for (let i = 0; i <= steps; i++) {
        const realizedFee = (i / steps) * maxFeeUsd;
        const stripPayout = Math.min(realizedFee, capDollar);
        const netHedgedCost = realizedFee - stripPayout + upfrontCost;
        unhedgedPts.push(`${i === 0 ? "M" : "L"}${toX(i).toFixed(1)},${toY(realizedFee).toFixed(1)}`);
        hedgedPts.push(`${i === 0 ? "M" : "L"}${toX(i).toFixed(1)},${toY(netHedgedCost).toFixed(1)}`);
      }

      const tickVals = [0, 0.25, 0.5, 0.75, 1].map((f) => Math.round(f * maxFeeUsd));
      return {
        w,
        h,
        padL,
        padR,
        padT,
        padB,
        plotW,
        plotH,
        dPrimary: unhedgedPts.join(" "),
        dSecondary: hedgedPts.join(" "),
        yTicks: tickVals.map((v) => ({ label: `$${v}`, y: toY(v) })),
        lockedApr: (lockedLongPriceUsd / 100) * (365 / 7) * 100,
        toX,
        toY,
      };
    }
  }, [mode, points, contracts, lockedLongPriceUsd, rMaxUsd]);

  const activePoint =
    mode === "mainnet30d" && hoverIdx !== null && points[hoverIdx]
      ? points[hoverIdx]
      : points[points.length - 1];

  return (
    <section className="panel" id="historical-squeeze-chart-panel">
      <div className="panel-header">
        <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
          <span className="panel-title">
            Historical Mainnet SOL Custody Borrow Rate &amp; Squeeze Carry Protection
          </span>
          <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>
            720 Cached On-Chain Hourly Snapshots ({historyJson.totalOpenSolPositionsScanned.toLocaleString()} Mainnet Positions Scanned)
          </span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            type="button"
            className={`mini-btn ${mode === "mainnet30d" ? "active" : ""}`}
            style={
              mode === "mainnet30d"
                ? { borderColor: "var(--border-strong)", color: "var(--text-primary)" }
                : undefined
            }
            onClick={() => setMode("mainnet30d")}
          >
            30d Realized Mainnet APR
          </button>
          <button
            type="button"
            className={`mini-btn ${mode === "squeezePayoff" ? "active" : ""}`}
            style={
              mode === "squeezePayoff"
                ? { borderColor: "var(--border-strong)", color: "var(--text-primary)" }
                : undefined
            }
            onClick={() => setMode("squeezePayoff")}
          >
            7d Squeeze Carry Payoff (${hedgedNotionalUsd.toLocaleString()} Notional)
          </button>
        </div>
      </div>

      <div className="panel-body" style={{ gap: 10 }}>
        <div
          style={{
            display: "flex",
            justifyContent: "space-between",
            alignItems: "center",
            flexWrap: "wrap",
            gap: 12,
            fontSize: 12,
          }}
        >
          {mode === "mainnet30d" ? (
            <>
              <div style={{ display: "flex", gap: 18, flexWrap: "wrap" }}>
                <span>
                  <span style={{ color: "var(--text-muted)" }}>30d Range: </span>
                  <strong className="mono">
                    {historyJson.summary30d.minAnnualizedAprPct.toFixed(2)}% –{" "}
                    {historyJson.summary30d.maxAnnualizedAprPct.toFixed(2)}% APR
                  </strong>
                </span>
                <span>
                  <span style={{ color: "var(--text-muted)" }}>30d Mean: </span>
                  <strong className="mono">
                    {historyJson.summary30d.meanAnnualizedAprPct.toFixed(2)}% APR
                  </strong>
                </span>
                <span>
                  <span style={{ color: "var(--text-muted)" }}>Vise Implied Lock: </span>
                  <strong className="mono" style={{ color: "var(--emerald)" }}>
                    {chartGeom.lockedApr.toFixed(2)}% APR (${lockedLongPriceUsd.toFixed(4)}/contract)
                  </strong>
                </span>
              </div>
              {activePoint && (
                <div className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                  {activePoint.isoUtc.slice(0, 16).replace("T", " ")} UTC · APR{" "}
                  <strong style={{ color: "var(--amber)" }}>
                    {activePoint.annualizedBorrowAprPct.toFixed(2)}%
                  </strong>{" "}
                  · CumRate {activePoint.cumulativeInterestRate}
                </div>
              )}
            </>
          ) : (
            <div style={{ display: "flex", gap: 18, flexWrap: "wrap" }}>
              <span>
                <span style={{ color: "var(--crimson)" }}>■ Unhedged Variable Drain: </span>
                <span className="mono">Linear 1:1 exposure to utilization spikes (up to 150% APR kink max)</span>
              </span>
              <span>
                <span style={{ color: "var(--emerald)" }}>■ Vise Rate Long Hedged Carry: </span>
                <span className="mono">
                  Flat ${(contracts * lockedLongPriceUsd).toFixed(2)} across [0, ${(contracts * rMaxUsd).toFixed(2)}] realized fees; bounded above R_max
                </span>
              </span>
            </div>
          )}
        </div>

        <svg
          viewBox={`0 0 ${chartGeom.w} ${chartGeom.h}`}
          style={{ width: "100%", height: "auto", display: "block", background: "var(--bg-canvas)", borderRadius: 4, border: "1px solid var(--border-subtle)" }}
          onMouseLeave={() => setHoverIdx(null)}
          onMouseMove={(e) => {
            if (mode !== "mainnet30d" || points.length < 2) return;
            const rect = e.currentTarget.getBoundingClientRect();
            const relX = ((e.clientX - rect.left) / rect.width) * chartGeom.w;
            const frac = Math.min(1, Math.max(0, (relX - chartGeom.padL) / chartGeom.plotW));
            setHoverIdx(Math.round(frac * (points.length - 1)));
          }}
        >
          {chartGeom.yTicks.map((t, idx) => (
            <g key={idx}>
              <line
                x1={chartGeom.padL}
                x2={chartGeom.w - chartGeom.padR}
                y1={t.y}
                y2={t.y}
                stroke="rgba(255,255,255,0.055)"
                strokeDasharray="3 3"
              />
              <text
                x={chartGeom.padL - 8}
                y={t.y + 4}
                textAnchor="end"
                fill="hsl(216, 12%, 48%)"
                fontSize="10.5"
                fontFamily="IBM Plex Mono, monospace"
              >
                {t.label}
              </text>
            </g>
          ))}

          <path
            d={chartGeom.dPrimary}
            fill="none"
            stroke={mode === "mainnet30d" ? "hsl(38, 92%, 54%)" : "hsl(0, 78%, 60%)"}
            strokeWidth="1.75"
          />
          <path
            d={chartGeom.dSecondary}
            fill="none"
            stroke="hsl(158, 72%, 44%)"
            strokeWidth="1.75"
            strokeDasharray={mode === "mainnet30d" ? "5 4" : undefined}
          />

          {mode === "mainnet30d" && hoverIdx !== null && points[hoverIdx] && (
            <line
              x1={chartGeom.toX(hoverIdx)}
              x2={chartGeom.toX(hoverIdx)}
              y1={chartGeom.padT}
              y2={chartGeom.h - chartGeom.padB}
              stroke="rgba(255,255,255,0.25)"
            />
          )}

          <text
            x={chartGeom.padL}
            y={chartGeom.h - 8}
            fill="hsl(216, 12%, 48%)"
            fontSize="10"
            fontFamily="IBM Plex Mono, monospace"
          >
            {mode === "mainnet30d"
              ? points[0]?.isoUtc.slice(0, 10)
              : "$0 Realized 7d Borrow Fee (0% APR)"}
          </text>
          <text
            x={chartGeom.w - chartGeom.padR}
            y={chartGeom.h - 8}
            textAnchor="end"
            fill="hsl(216, 12%, 48%)"
            fontSize="10"
            fontFamily="IBM Plex Mono, monospace"
          >
            {mode === "mainnet30d"
              ? points[points.length - 1]?.isoUtc.slice(0, 10)
              : `Cap Breach Tail ($${Math.round(contracts * rMaxUsd * 1.65)} Realized 7d Borrow Fee)`}
          </text>
        </svg>
      </div>
    </section>
  );
}
