"use client";

import React, { useMemo, useState } from "react";
import historyJson from "@/data/sol_borrow_history_30d.json";
import jumpCurvesJson from "@/data/jump_rate_curves.json";

interface HourlyPoint {
  timestamp: number;
  isoUtc: string;
  cumulativeInterestRate: number;
  hourlyRateDelta: number;
  hourlyBorrowPct: number;
  annualizedBorrowAprPct: number;
}

interface CurvePoint {
  utilizationPct: number;
  annualizedAprPct: number;
  hourlyBorrowPct: number;
}

export function SqueezePainChart({
  custodyKind = "sol",
  liveUtilizationPct,
  liveAprPct,
  lockedLongPriceUsd = 0.2518,
  notionalUsd = 100,
  capBps = 150,
  epochDurationSecs = 7 * 86_400,
}: {
  custodyKind?: "sol" | "usdc";
  liveUtilizationPct?: number;
  liveAprPct?: number;
  lockedLongPriceUsd?: number;
  notionalUsd?: number;
  capBps?: number;
  epochDurationSecs?: number;
}) {
  const [view, setView] = useState<"jumpCurve" | "calmRegime30d">("jumpCurve");
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);

  const curveData = jumpCurvesJson.custodies[custodyKind];
  const curvePoints = curveData.curvePoints as CurvePoint[];
  const historyPoints = (historyJson.hourlyPoints as HourlyPoint[]) || [];

  const effectiveTenorDays =
    epochDurationSecs < 3600 ? 7 : Math.max(1, epochDurationSecs / 86_400);
  const lockedAprPct =
    notionalUsd > 0 ? (lockedLongPriceUsd / notionalUsd) * (365 / effectiveTenorDays) * 100 : 0;
  const epochCapAprPct = (capBps / 100) * (365 / effectiveTenorDays);

  const curUtilPct =
    typeof liveUtilizationPct === "number" && Number.isFinite(liveUtilizationPct)
      ? liveUtilizationPct
      : curveData.fixtureSnapshot.utilizationPct;
  const curAprPct =
    typeof liveAprPct === "number" && Number.isFinite(liveAprPct)
      ? liveAprPct
      : curveData.fixtureSnapshot.annualizedAprPct;

  const geom = useMemo(() => {
    const w = 960;
    const h = 248;
    const padL = 56;
    const padR = 24;
    const padT = 20;
    const padB = 30;
    const plotW = w - padL - padR;
    const plotH = h - padT - padB;

    if (view === "jumpCurve") {
      const maxCurveApr = curveData.jumpRateState.maxAprPct;
      const yMax = Math.max(maxCurveApr, Math.min(maxCurveApr * 1.15, epochCapAprPct * 1.05));
      const yMin = 0;

      const toX = (uPct: number) => padL + (Math.min(100, Math.max(0, uPct)) / 100) * plotW;
      const toY = (apr: number) =>
        padT + plotH - ((Math.min(yMax, Math.max(yMin, apr)) - yMin) / (yMax - yMin)) * plotH;

      const dCurve = curvePoints
        .map((p, i) => `${i === 0 ? "M" : "L"}${toX(p.utilizationPct).toFixed(1)},${toY(p.annualizedAprPct).toFixed(1)}`)
        .join(" ");

      const kinkU = curveData.jumpRateState.targetUtilizationPct;
      const kinkApr = curveData.jumpRateState.targetAprPct;
      const kinkX = toX(kinkU);
      const kinkY = toY(kinkApr);

      // Post-kink shaded acceleration zone
      const postKinkPts = curvePoints.filter((p) => p.utilizationPct >= kinkU);
      const dAccelerationArea =
        postKinkPts.length > 1
          ? [
              `M${toX(postKinkPts[0].utilizationPct).toFixed(1)},${(padT + plotH).toFixed(1)}`,
              ...postKinkPts.map(
                (p) => `L${toX(p.utilizationPct).toFixed(1)},${toY(p.annualizedAprPct).toFixed(1)}`
              ),
              `L${toX(postKinkPts[postKinkPts.length - 1].utilizationPct).toFixed(1)},${(padT + plotH).toFixed(1)}`,
              "Z",
            ].join(" ")
          : "";

      const tickStep = maxCurveApr >= 100 ? 30 : 3;
      const yTicks: Array<{ label: string; y: number }> = [];
      for (let v = 0; v <= Math.ceil(yMax); v += tickStep) {
        if (v <= yMax + 0.01) {
          yTicks.push({ label: `${v}%`, y: toY(v) });
        }
      }

      const xTicks = [0, 20, 40, 60, kinkU, 100]
        .filter((v, idx, arr) => arr.indexOf(v) === idx)
        .sort((a, b) => a - b)
        .map((u) => ({ label: `${u}%`, x: toX(u), isKink: u === kinkU }));

      return {
        w,
        h,
        padL,
        padR,
        padT,
        padB,
        plotW,
        plotH,
        yMax,
        dCurve,
        dAccelerationArea,
        kinkX,
        kinkY,
        kinkU,
        kinkApr,
        liveX: toX(curUtilPct),
        liveY: toY(curAprPct),
        lockedY: toY(lockedAprPct),
        capY: toY(Math.min(yMax, epochCapAprPct)),
        capAboveAxis: epochCapAprPct > yMax,
        yTicks,
        xTicks,
        toX,
        toY,
      };
    } else {
      const minApr = 12.0;
      const maxApr = 15.5;
      const toX = (i: number) =>
        padL + (i / Math.max(1, historyPoints.length - 1)) * plotW;
      const toY = (apr: number) =>
        padT +
        plotH -
        ((Math.min(maxApr, Math.max(minApr, apr)) - minApr) / (maxApr - minApr)) * plotH;

      const dHistory = historyPoints
        .map(
          (p, i) =>
            `${i === 0 ? "M" : "L"}${toX(i).toFixed(1)},${toY(p.annualizedBorrowAprPct).toFixed(1)}`
        )
        .join(" ");

      return {
        w,
        h,
        padL,
        padR,
        padT,
        padB,
        plotW,
        plotH,
        yMax: maxApr,
        dCurve: dHistory,
        dAccelerationArea: "",
        kinkX: 0,
        kinkY: 0,
        kinkU: curveData.jumpRateState.targetUtilizationPct,
        kinkApr: curveData.jumpRateState.targetAprPct,
        liveX: 0,
        liveY: 0,
        lockedY: toY(lockedAprPct),
        capY: padT,
        capAboveAxis: true,
        yTicks: [12, 13, 14, 15].map((v) => ({ label: `${v}%`, y: toY(v) })),
        xTicks: [],
        toX,
        toY,
      };
    }
  }, [
    view,
    curveData,
    curvePoints,
    historyPoints,
    curUtilPct,
    curAprPct,
    lockedAprPct,
    epochCapAprPct,
  ]);

  const hoveredCurvePoint =
    view === "jumpCurve" && hoverIdx !== null && curvePoints[hoverIdx]
      ? curvePoints[hoverIdx]
      : null;
  const hoveredHistoryPoint =
    view === "calmRegime30d" && hoverIdx !== null && historyPoints[hoverIdx]
      ? historyPoints[hoverIdx]
      : historyPoints[historyPoints.length - 1];

  return (
    <section className="panel" id="rate-risk-curve-panel">
      <div className="panel-header">
        <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
          <span className="panel-title">Carry Regime &amp; Jump-Curve Risk</span>
          <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>
            {view === "jumpCurve"
              ? `Verified Mainnet ${curveData.scopeLabel} JumpRateState (offsets 352..384)`
              : `Calm Regime Realized Carry · 720 Mainnet Hourly Points (${historyJson.totalOpenSolPositionsScanned.toLocaleString()} Positions Scanned)`}
          </span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            id="chart-tab-jump-curve"
            type="button"
            className="mini-btn"
            style={
              view === "jumpCurve"
                ? { borderColor: "var(--border-strong)", color: "var(--text-primary)", background: "var(--bg-control-hover)" }
                : undefined
            }
            onClick={() => {
              setHoverIdx(null);
              setView("jumpCurve");
            }}
          >
            On-Chain Jump-Rate Curve
          </button>
          <button
            id="chart-tab-calm-30d"
            type="button"
            className="mini-btn"
            style={
              view === "calmRegime30d"
                ? { borderColor: "var(--border-strong)", color: "var(--text-primary)", background: "var(--bg-control-hover)" }
                : undefined
            }
            onClick={() => {
              setHoverIdx(null);
              setView("calmRegime30d");
            }}
          >
            30d Realized Carry (Calm Regime)
          </button>
        </div>
      </div>

      <div className="panel-body" style={{ gap: 10 }}>
        {view === "jumpCurve" ? (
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
            <div style={{ display: "flex", gap: 16, flexWrap: "wrap" }}>
              <span>
                <span style={{ color: "var(--emerald)" }}>● Live Custody: </span>
                <strong className="mono">
                  {curUtilPct.toFixed(2)}% util → {curAprPct.toFixed(2)}% APR
                </strong>
              </span>
              <span>
                <span style={{ color: "var(--crimson)" }}>▲ Jump Kink: </span>
                <strong className="mono">
                  {curveData.jumpRateState.targetUtilizationPct}% util ({curveData.jumpRateState.targetAprPct}% → {curveData.jumpRateState.maxAprPct}% APR)
                </strong>
              </span>
              <span>
                <span style={{ color: "var(--emerald)" }}>╌ Vise Fixed Strip: </span>
                <strong className="mono">{lockedAprPct.toFixed(2)}% APR</strong>
              </span>
              <span>
                <span style={{ color: "var(--ice)" }}>╌ Epoch Cap ({capBps} bps / {Math.round(effectiveTenorDays)}d): </span>
                <strong className="mono">{epochCapAprPct.toFixed(1)}% APR ceiling</strong>
              </span>
            </div>

            {hoveredCurvePoint && (
              <div className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                Util <strong>{hoveredCurvePoint.utilizationPct.toFixed(0)}%</strong> · Borrow APR{" "}
                <strong style={{ color: "var(--amber)" }}>
                  {hoveredCurvePoint.annualizedAprPct.toFixed(2)}%
                </strong>{" "}
                ({hoveredCurvePoint.hourlyBorrowPct.toFixed(5)}%/hr)
              </div>
            )}
          </div>
        ) : (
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
            <div style={{ display: "flex", gap: 16, flexWrap: "wrap" }}>
              <span>
                <strong style={{ color: "var(--text-primary)" }}>
                  Calm Regime Realized Carry
                </strong>
                <span style={{ color: "var(--text-muted)" }}>
                  {" "}— why Rate Long protection is cheap to lock in before utilization crosses the{" "}
                  {jumpCurvesJson.custodies.sol.jumpRateState.targetUtilizationPct}% Jump kink.
                </span>
              </span>
              <span>
                <span style={{ color: "var(--text-muted)" }}>30d SOL Range: </span>
                <strong className="mono">
                  {historyJson.summary30d.minAnnualizedAprPct.toFixed(2)}%–
                  {historyJson.summary30d.maxAnnualizedAprPct.toFixed(2)}% APR
                </strong>{" "}
                (mean <span className="mono">{historyJson.summary30d.meanAnnualizedAprPct.toFixed(2)}%</span>)
              </span>
            </div>
            {hoveredHistoryPoint && (
              <div className="mono" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                {hoveredHistoryPoint.isoUtc.slice(0, 16).replace("T", " ")} UTC · APR{" "}
                <strong style={{ color: "var(--amber)" }}>
                  {hoveredHistoryPoint.annualizedBorrowAprPct.toFixed(2)}%
                </strong>
              </div>
            )}
          </div>
        )}

        <svg
          id="rate-risk-curve-svg"
          viewBox={`0 0 ${geom.w} ${geom.h}`}
          style={{
            width: "100%",
            height: "auto",
            display: "block",
            background: "var(--bg-canvas)",
            borderRadius: 4,
            border: "1px solid var(--border-subtle)",
          }}
          onMouseLeave={() => setHoverIdx(null)}
          onMouseMove={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const relX = ((e.clientX - rect.left) / rect.width) * geom.w;
            const frac = Math.min(1, Math.max(0, (relX - geom.padL) / geom.plotW));
            if (view === "jumpCurve") {
              setHoverIdx(Math.round(frac * (curvePoints.length - 1)));
            } else if (historyPoints.length > 1) {
              setHoverIdx(Math.round(frac * (historyPoints.length - 1)));
            }
          }}
        >
          {/* Horizontal grid & Y axis ticks */}
          {geom.yTicks.map((t, idx) => (
            <g key={idx}>
              <line
                x1={geom.padL}
                x2={geom.w - geom.padR}
                y1={t.y}
                y2={t.y}
                stroke="rgba(255,255,255,0.055)"
                strokeDasharray="3 3"
              />
              <text
                x={geom.padL - 8}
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

          {view === "jumpCurve" ? (
            <>
              {/* Post-kink steep acceleration fill */}
              {geom.dAccelerationArea && (
                <path d={geom.dAccelerationArea} fill="hsla(0, 78%, 60%, 0.085)" />
              )}

              {/* Kink vertical guide */}
              <line
                x1={geom.kinkX}
                x2={geom.kinkX}
                y1={geom.padT}
                y2={geom.h - geom.padB}
                stroke="hsla(0, 78%, 60%, 0.45)"
                strokeDasharray="4 4"
              />
              <text
                x={geom.kinkX - 6}
                y={geom.padT + 12}
                textAnchor="end"
                fill="hsl(0, 78%, 68%)"
                fontSize="10"
                fontFamily="IBM Plex Mono, monospace"
              >
                KINK {geom.kinkU}% ({geom.kinkApr}% APR)
              </text>

              {/* Vise epoch cap annualized ceiling line */}
              <line
                x1={geom.padL}
                x2={geom.w - geom.padR}
                y1={geom.capY}
                y2={geom.capY}
                stroke="hsl(198, 86%, 58%)"
                strokeWidth="1.25"
                strokeDasharray="6 4"
              />
              <text
                x={geom.padL + 6}
                y={Math.max(geom.padT + 11, geom.capY - 5)}
                fill="hsl(198, 86%, 68%)"
                fontSize="10"
                fontFamily="IBM Plex Mono, monospace"
              >
                VISE EPOCH CAP CEILING: {epochCapAprPct.toFixed(1)}% APR
                {geom.capAboveAxis ? " (ABOVE 100% UTIL MAX)" : ""}
              </text>

              {/* Vise implied fixed strip APR line */}
              <line
                x1={geom.padL}
                x2={geom.w - geom.padR}
                y1={geom.lockedY}
                y2={geom.lockedY}
                stroke="hsl(158, 72%, 44%)"
                strokeWidth="1.25"
                strokeDasharray="4 3"
              />
              <text
                x={geom.w - geom.padR - 6}
                y={Math.min(geom.h - geom.padB - 4, geom.lockedY - 5)}
                textAnchor="end"
                fill="hsl(158, 72%, 52%)"
                fontSize="10"
                fontFamily="IBM Plex Mono, monospace"
              >
                VISE FIXED STRIP: {lockedAprPct.toFixed(2)}% APR
              </text>

              {/* Piecewise-linear on-chain Jump-Rate curve */}
              <path
                d={geom.dCurve}
                fill="none"
                stroke="hsl(38, 92%, 54%)"
                strokeWidth="2.2"
              />

              {/* Kink vertex marker */}
              <circle
                cx={geom.kinkX}
                cy={geom.kinkY}
                r="4"
                fill="hsl(0, 78%, 60%)"
                stroke="hsl(220, 26%, 5%)"
                strokeWidth="1.5"
              />

              {/* Live current Custody utilization & APR dot */}
              <circle
                cx={geom.liveX}
                cy={geom.liveY}
                r="5.5"
                fill="hsl(158, 72%, 44%)"
                stroke="hsl(210, 20%, 94%)"
                strokeWidth="1.8"
              />
              <text
                x={Math.min(geom.w - geom.padR - 120, geom.liveX + 10)}
                y={Math.max(geom.padT + 24, geom.liveY - 8)}
                fill="hsl(210, 20%, 94%)"
                fontSize="10.5"
                fontWeight="600"
                fontFamily="IBM Plex Mono, monospace"
              >
                LIVE: {curUtilPct.toFixed(1)}% / {curAprPct.toFixed(2)}%
              </text>

              {/* Hover crosshair */}
              {hoveredCurvePoint && (
                <line
                  x1={geom.toX(hoveredCurvePoint.utilizationPct)}
                  x2={geom.toX(hoveredCurvePoint.utilizationPct)}
                  y1={geom.padT}
                  y2={geom.h - geom.padB}
                  stroke="rgba(255,255,255,0.22)"
                />
              )}

              {/* X-axis utilization ticks */}
              {geom.xTicks.map((xt, idx) => (
                <text
                  key={idx}
                  x={xt.x}
                  y={geom.h - 10}
                  textAnchor="middle"
                  fill={xt.isKink ? "hsl(0, 78%, 68%)" : "hsl(216, 12%, 48%)"}
                  fontSize="10"
                  fontFamily="IBM Plex Mono, monospace"
                >
                  {xt.label}
                </text>
              ))}
            </>
          ) : (
            <>
              {/* Calm regime 30d realized APR series */}
              <path
                d={geom.dCurve}
                fill="none"
                stroke="hsl(38, 92%, 54%)"
                strokeWidth="1.8"
              />
              <line
                x1={geom.padL}
                x2={geom.w - geom.padR}
                y1={geom.lockedY}
                y2={geom.lockedY}
                stroke="hsl(158, 72%, 44%)"
                strokeWidth="1.4"
                strokeDasharray="5 4"
              />
              {hoverIdx !== null && historyPoints[hoverIdx] && (
                <line
                  x1={geom.toX(hoverIdx)}
                  x2={geom.toX(hoverIdx)}
                  y1={geom.padT}
                  y2={geom.h - geom.padB}
                  stroke="rgba(255,255,255,0.25)"
                />
              )}
              <text
                x={geom.padL}
                y={geom.h - 10}
                fill="hsl(216, 12%, 48%)"
                fontSize="10"
                fontFamily="IBM Plex Mono, monospace"
              >
                {historyPoints[0]?.isoUtc.slice(0, 10)} (Calm Regime Start)
              </text>
              <text
                x={geom.w - geom.padR}
                y={geom.h - 10}
                textAnchor="end"
                fill="hsl(216, 12%, 48%)"
                fontSize="10"
                fontFamily="IBM Plex Mono, monospace"
              >
                {historyPoints[historyPoints.length - 1]?.isoUtc.slice(0, 10)} (720h Mainnet Snapshot)
              </text>
            </>
          )}
        </svg>
      </div>
    </section>
  );
}
