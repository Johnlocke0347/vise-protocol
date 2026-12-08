"use client";

import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import dynamic from "next/dynamic";
import { useConnection, useWallet } from "@solana/wallet-adapter-react";
import devnetManifest from "@/data/devnet_markets.json";
import fallbackTelemetry from "@/data/live_telemetry.json";
import {
  INTENT_BUY_LONG,
  INTENT_BUY_SHORT,
  INTENT_SELL_LONG,
  INTENT_SELL_SHORT,
  LiveMarketState,
  buildCancelOrderTx,
  buildClaimProceedsTx,
  buildCompleteSetTx,
  buildPlaceOrderTx,
  buildRedeemSettledTx,
  computeImpliedAprPct,
  fetchLiveMarketState,
} from "@/lib/viseClient";
import { SqueezePainChart } from "./SqueezePainChart";

const WalletMultiButtonDynamic = dynamic(
  async () => (await import("@solana/wallet-adapter-react-ui")).WalletMultiButton,
  { ssr: false }
);

type MarketKey = "flagshipSol7d" | "usdcShorts7d" | "fastDemoSol";
type TicketTab = "capLong" | "fixedShort" | "mintRedeem";

function shortAddr(pk: string): string {
  if (!pk || pk.length < 10) return pk;
  return `${pk.slice(0, 4)}…${pk.slice(-4)}`;
}

function explorerAccountUrl(pk: string): string {
  return `https://solscan.io/account/${pk}?cluster=devnet`;
}

function explorerTxUrl(sig: string): string {
  return `https://solscan.io/tx/${sig}?cluster=devnet`;
}

function formatMicroUsdc(val: bigint | number, decimals = 6): string {
  const num = typeof val === "bigint" ? Number(val) : val;
  return (num / 1_000_000).toLocaleString("en-US", {
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  });
}

function formatUtcTimestamp(tel: any): string {
  const iso: string | undefined = tel?.fetchedAtIso;
  if (iso && typeof iso === "string") {
    return iso.replace("T", " ").slice(0, 16) + " UTC";
  }
  const unix = Number(tel?.fetchedAtUnix ?? 0);
  if (unix > 0) {
    return new Date(unix * 1000).toISOString().replace("T", " ").slice(0, 16) + " UTC";
  }
  return "unknown time";
}

async function confirmSignatureHttp(
  connection: { getSignatureStatuses: (sigs: string[], cfg?: any) => Promise<any> },
  signature: string,
  timeoutMs = 45_000
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const res = await connection.getSignatureStatuses([signature], {
      searchTransactionHistory: true,
    });
    const st = res?.value?.[0];
    if (st) {
      if (st.err) {
        throw new Error(`Transaction failed on-chain: ${JSON.stringify(st.err)}`);
      }
      if (st.confirmationStatus === "confirmed" || st.confirmationStatus === "finalized") {
        return;
      }
    }
    await new Promise((r) => setTimeout(r, 750));
  }
  throw new Error(`Confirmation timeout waiting for ${signature}`);
}

export function ViseTerminal() {
  const { connection } = useConnection();
  const { publicKey, sendTransaction, connected } = useWallet();

  const [selectedMarket, setSelectedMarket] = useState<MarketKey>("flagshipSol7d");
  const [ticketTab, setTicketTab] = useState<TicketTab>("capLong");
  const [tradeDirection, setTradeDirection] = useState<"buy" | "sell">("buy");
  const [csMode, setCsMode] = useState<"mint" | "redeem">("mint");

  const [qtyStr, setQtyStr] = useState<string>("2");
  const [priceStr, setPriceStr] = useState<string>("0.2818");
  const [ioc, setIoc] = useState<boolean>(true);
  const [postOnly, setPostOnly] = useState<boolean>(false);

  const [marketState, setMarketState] = useState<LiveMarketState | null>(null);
  const [telemetry, setTelemetry] = useState<any>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [submitting, setSubmitting] = useState<boolean>(false);
  const [faucetLoading, setFaucetLoading] = useState<boolean>(false);
  const [walletClusterWarning, setWalletClusterWarning] = useState<boolean>(false);
  const [solDripUnavailableMsg, setSolDripUnavailableMsg] = useState<string | null>(null);
  const [statusBanner, setStatusBanner] = useState<{
    kind: "ok" | "error";
    text: string;
    txSig?: string;
  } | null>(null);

  const manifestEntry = (devnetManifest.markets as any)[selectedMarket];
  const quoterWallet = devnetManifest.wallets.quoter;
  const refreshSeqRef = useRef(0);

  const refreshAll = useCallback(async () => {
    const reqSeq = ++refreshSeqRef.current;
    try {
      const [liveState, telRes] = await Promise.all([
        fetchLiveMarketState(
          connection,
          manifestEntry.market,
          quoterWallet,
          publicKey,
          {
            orderBook: manifestEntry.orderBook,
            usdcMint: devnetManifest.collateral.usdcMint,
            settlementVault: manifestEntry.settlementVault,
            longMint: manifestEntry.longMint,
            shortMint: manifestEntry.shortMint,
            usdcEscrowVault: manifestEntry.usdcEscrowVault,
            longEscrowVault: manifestEntry.longEscrowVault,
            shortEscrowVault: manifestEntry.shortEscrowVault,
          }
        ),
        fetch("/api/telemetry", { cache: "no-store" })
          .then(async (r) => {
            if (!r.ok) throw new Error(`HTTP ${r.status}`);
            return await r.json();
          })
          .catch(() => ({
            ...fallbackTelemetry,
            live: false,
            stale: true,
            staleReason: "Telemetry endpoint unreachable — displaying cached Custody snapshot",
          })),
      ]);
      if (reqSeq !== refreshSeqRef.current) return;
      setMarketState(liveState);
      if (telRes) setTelemetry(telRes);
    } catch (err: any) {
      console.error("Failed to fetch live market state:", err);
    } finally {
      if (reqSeq === refreshSeqRef.current) {
        setLoading(false);
      }
    }
  }, [connection, manifestEntry, quoterWallet, publicKey]);

  useEffect(() => {
    setLoading(true);
    refreshAll();
    const timer = setInterval(refreshAll, 10_000);
    return () => clearInterval(timer);
  }, [refreshAll]);

  // Autofill sensible default limit price when switching market or tab
  useEffect(() => {
    if (!marketState) return;
    if (ticketTab === "capLong") {
      if (tradeDirection === "buy" && marketState.asks.length > 0) {
        setPriceStr((marketState.asks[0].normPriceMicroUsdc / 1e6).toFixed(4));
      } else if (tradeDirection === "sell" && marketState.bids.length > 0) {
        setPriceStr((marketState.bids[0].normPriceMicroUsdc / 1e6).toFixed(4));
      }
    } else if (ticketTab === "fixedShort") {
      if (tradeDirection === "buy" && marketState.bids.length > 0) {
        setPriceStr((marketState.bids[0].shortPriceMicroUsdc / 1e6).toFixed(4));
      } else if (tradeDirection === "sell" && marketState.asks.length > 0) {
        setPriceStr((marketState.asks[0].shortPriceMicroUsdc / 1e6).toFixed(4));
      }
    }
  }, [selectedMarket, ticketTab, tradeDirection, marketState?.marketPubkey]);

  const parsedQty = Math.max(0, Math.floor(Number(qtyStr) || 0));
  const parsedPriceMicro = Math.round((Number(priceStr) || 0) * 1_000_000);
  const rMaxMicro = marketState?.rMaxMicroUsdc ?? manifestEntry.rMaxMicroUsdc;
  const notionalMicro =
    marketState?.notionalPerContractMicroUsdc ?? manifestEntry.notionalPerContractMicroUsdc;
  const epochDurationSecs = marketState
    ? Math.max(1, marketState.epochEnd - marketState.epochStart)
    : 604_800;

  const activeIntent = useMemo(() => {
    if (ticketTab === "capLong") {
      return tradeDirection === "buy" ? INTENT_BUY_LONG : INTENT_SELL_LONG;
    }
    return tradeDirection === "buy" ? INTENT_BUY_SHORT : INTENT_SELL_SHORT;
  }, [ticketTab, tradeDirection]);

  const impliedNormLongMicro = useMemo(() => {
    if (ticketTab === "capLong") return parsedPriceMicro;
    return Math.max(0, rMaxMicro - parsedPriceMicro);
  }, [ticketTab, parsedPriceMicro, rMaxMicro]);

  const impliedTicketApr = computeImpliedAprPct(
    impliedNormLongMicro,
    notionalMicro,
    epochDurationSecs
  );

  const handleFaucet = async () => {
    if (!publicKey) return;
    setFaucetLoading(true);
    setStatusBanner(null);
    try {
      const res = await fetch("/api/faucet-usdc", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ recipient: publicKey.toBase58() }),
      });
      const data = await res.json();
      if (!res.ok) throw new Error(data?.error ?? "Devnet Test USDC faucet request failed");

      const solDrippedUi = Number(data.solDrippedUi ?? 0);
      const dripStatus = String(data.solDripStatus ?? "");
      if (dripStatus === "skipped_low_authority_balance" || dripStatus === "disabled") {
        setSolDripUnavailableMsg(
          data.solDripNote ??
            "Devnet SOL gas drip is currently unavailable. Get Devnet SOL at https://faucet.solana.com."
        );
      } else {
        setSolDripUnavailableMsg(null);
      }

      const solSuffix =
        solDrippedUi > 0
          ? ` + ${solDrippedUi} Devnet SOL`
          : dripStatus === "skipped_low_authority_balance" || dripStatus === "disabled"
          ? " (SOL drip unavailable — get Devnet SOL at faucet.solana.com)"
          : "";

      setStatusBanner({
        kind: "ok",
        text: `Minted ${(data.amountUi ?? 1000).toLocaleString()} Devnet Test USDC${solSuffix} to ${shortAddr(
          publicKey.toBase58()
        )}`,
        txSig: data.signature,
      });
      await refreshAll();
    } catch (err: any) {
      setStatusBanner({ kind: "error", text: err?.message ?? "Faucet error" });
    } finally {
      setFaucetLoading(false);
    }
  };

  const handleExecuteTrade = async () => {
    if (!publicKey || !marketState) return;
    setSubmitting(true);
    setStatusBanner(null);
    try {
      let tx;
      let desc = "";
      if (ticketTab === "mintRedeem") {
        tx = await buildCompleteSetTx(connection, publicKey, marketState, csMode, parsedQty);
        desc =
          csMode === "mint"
            ? `Minted ${parsedQty} Complete Sets ($${((parsedQty * rMaxMicro) / 1e6).toFixed(2)} locked)`
            : `Redeemed ${parsedQty} Complete Sets`;
      } else {
        tx = await buildPlaceOrderTx(connection, publicKey, marketState, {
          intent: activeIntent,
          priceMicroUsdc: parsedPriceMicro,
          qty: parsedQty,
          ioc,
          postOnly,
        });
        desc = `Executed ${
          ticketTab === "capLong"
            ? tradeDirection === "buy"
              ? "Buy Rate Long"
              : "Sell Rate Long"
            : tradeDirection === "buy"
            ? "Buy Rate Short"
            : "Sell Rate Short"
        } (${parsedQty} contracts @ $${(parsedPriceMicro / 1e6).toFixed(4)})`;
      }

      const sig = await sendTransaction(tx, connection, { preflightCommitment: "confirmed" });
      await confirmSignatureHttp(connection, sig);

      setWalletClusterWarning(false);
      setStatusBanner({ kind: "ok", text: desc, txSig: sig });
      await refreshAll();
    } catch (err: any) {
      const msg = String(err?.message ?? "Transaction failed");
      if (/blockhash|network|cluster|devnet|mainnet|simulation|accountnotfound|insufficient/i.test(msg)) {
        setWalletClusterWarning(true);
      }
      setStatusBanner({
        kind: "error",
        text: msg,
      });
    } finally {
      setSubmitting(false);
    }
  };

  const handleRedeemSettled = async (leg: "long" | "short") => {
    if (!publicKey || !marketState) return;
    const qty =
      leg === "long" ? Number(marketState.userLongBalance) : Number(marketState.userShortBalance);
    if (qty <= 0) return;
    setSubmitting(true);
    setStatusBanner(null);
    try {
      const tx = await buildRedeemSettledTx(connection, publicKey, marketState, leg, qty);
      const sig = await sendTransaction(tx, connection, { preflightCommitment: "confirmed" });
      await confirmSignatureHttp(connection, sig);
      setStatusBanner({
        kind: "ok",
        text: `Redeemed ${qty} settled Rate ${leg === "long" ? "Long" : "Short"} strips`,
        txSig: sig,
      });
      await refreshAll();
    } catch (err: any) {
      setStatusBanner({ kind: "error", text: err?.message ?? "Redemption failed" });
    } finally {
      setSubmitting(false);
    }
  };

  const handleCancelOrder = async (orderId: number) => {
    if (!publicKey || !marketState) return;
    setSubmitting(true);
    setStatusBanner(null);
    try {
      const tx = await buildCancelOrderTx(connection, publicKey, marketState, orderId);
      const sig = await sendTransaction(tx, connection, { preflightCommitment: "confirmed" });
      await confirmSignatureHttp(connection, sig);
      setStatusBanner({
        kind: "ok",
        text: `Cancelled resting order #${orderId}`,
        txSig: sig,
      });
      await refreshAll();
    } catch (err: any) {
      setStatusBanner({ kind: "error", text: err?.message ?? "Cancel failed" });
    } finally {
      setSubmitting(false);
    }
  };

  const handleClaimProceeds = async () => {
    if (!publicKey || !marketState) return;
    setSubmitting(true);
    setStatusBanner(null);
    try {
      const tx = await buildClaimProceedsTx(connection, publicKey, marketState);
      const sig = await sendTransaction(tx, connection, { preflightCommitment: "confirmed" });
      await confirmSignatureHttp(connection, sig);
      setStatusBanner({
        kind: "ok",
        text: "Swept embedded maker claim ledger proceeds to wallet",
        txSig: sig,
      });
      await refreshAll();
    } catch (err: any) {
      setStatusBanner({ kind: "error", text: err?.message ?? "Claim failed" });
    } finally {
      setSubmitting(false);
    }
  };

  const solTel = telemetry?.custodies?.sol;
  const usdcTel = telemetry?.custodies?.usdc;
  const bestAsk = marketState?.asks[0];
  const bestBid = marketState?.bids[0];
  const midLongUsd =
    bestAsk && bestBid
      ? (bestAsk.normPriceMicroUsdc + bestBid.normPriceMicroUsdc) / 2_000_000
      : 0.2518;

  const hasUserClaimable =
    (marketState?.userClaimableUsdc ?? 0) > 0 ||
    (marketState?.userClaimableLong ?? 0) > 0 ||
    (marketState?.userClaimableShort ?? 0) > 0;

  return (
    <div className="terminal-shell">
      {/* Header & Live Mainnet Jupiter Perps Custody Telemetry */}
      <header className="top-bar">
        <div className="brand-group">
          <h1 className="brand-title">VISE</h1>
          <span className="brand-subtitle">
            Zero-Liquidation Perpetual Borrow-Rate Strips · Solana Devnet
          </span>
        </div>

        <div className="telemetry-strip" aria-label="Live Mainnet Jupiter Custody Telemetry">
          <div className="telemetry-item">
            <span className="telemetry-label">Mainnet SOL-Collateral Longs:</span>
            <span className="telemetry-val" style={{ color: "var(--emerald)" }}>
              {solTel ? `${solTel.annualizedBorrowAprPct.toFixed(2)}% APR` : "13.13% APR"}
            </span>
            <span className="mono" style={{ color: "var(--text-muted)", fontSize: 11 }}>
              Util {solTel ? `${solTel.utilizationPct.toFixed(1)}%` : "10.0%"}
            </span>
          </div>
          <div className="telemetry-divider" />
          <div className="telemetry-item">
            <span className="telemetry-label">Mainnet USDC-Collateral Shorts:</span>
            <span className="telemetry-val" style={{ color: "var(--amber)" }}>
              {usdcTel ? `${usdcTel.annualizedBorrowAprPct.toFixed(2)}% APR` : "5.74% APR"}
            </span>
            <span className="mono" style={{ color: "var(--text-muted)", fontSize: 11 }}>
              Util {usdcTel ? `${usdcTel.utilizationPct.toFixed(1)}%` : "60.7%"}
            </span>
          </div>
          {telemetry && (telemetry.live === false || telemetry.stale) ? (
            <>
              <div className="telemetry-divider" />
              <span
                id="telemetry-stale-badge"
                className="tag tag-warn mono"
                title={
                  telemetry.staleReason ??
                  "Mainnet telemetry RPC unreachable; showing cached snapshot"
                }
                style={{ fontSize: 10.5, whiteSpace: "nowrap" }}
              >
                STALE DATA · {formatUtcTimestamp(telemetry)}
              </span>
            </>
          ) : telemetry?.live ? (
            <>
              <div className="telemetry-divider" />
              <span
                id="telemetry-live-badge"
                className="tag tag-pass mono"
                title={`Mainnet Custody read-only telemetry fetched ${formatUtcTimestamp(telemetry)}`}
                style={{ fontSize: 10.5, whiteSpace: "nowrap" }}
              >
                LIVE
              </span>
            </>
          ) : null}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <WalletMultiButtonDynamic />
        </div>
      </header>

      {/* Market Selector & Epoch Parameters */}
      <nav className="market-bar" aria-label="Market Selector">
        <div className="market-tabs">
          <button
            id="market-tab-flagshipSol7d"
            type="button"
            className={`market-tab ${selectedMarket === "flagshipSol7d" ? "active" : ""}`}
            onClick={() => setSelectedMarket("flagshipSol7d")}
          >
            SOL-collateral longs · 14d Flagship
          </button>
          <button
            id="market-tab-usdcShorts7d"
            type="button"
            className={`market-tab ${selectedMarket === "usdcShorts7d" ? "active" : ""}`}
            onClick={() => setSelectedMarket("usdcShorts7d")}
          >
            USDC-collateral shorts · 14d
          </button>
          <button
            id="market-tab-fastDemoSol"
            type="button"
            className={`market-tab ${selectedMarket === "fastDemoSol" ? "active" : ""}`}
            onClick={() => setSelectedMarket("fastDemoSol")}
          >
            SOL-collateral longs · Settled Demo
          </button>
        </div>

        <div className="market-metrics">
          <div className="metric-cell">
            <span className="metric-k">Notional / Contract</span>
            <span className="metric-v">${(notionalMicro / 1e6).toFixed(0)} USDC</span>
          </div>
          <div className="metric-cell">
            <span className="metric-k">Epoch Cap (R_max)</span>
            <span className="metric-v">
              ${(rMaxMicro / 1e6).toFixed(2)} ({marketState?.capBps ?? manifestEntry.capBps} bps)
            </span>
          </div>
          <div className="metric-cell">
            <span className="metric-k">Sets Outstanding</span>
            <span className="metric-v" id="header-sets-outstanding">
              {marketState ? marketState.totalSetsOutstanding : "—"}
            </span>
          </div>
          <div className="metric-cell">
            <span className="metric-k">Market Status</span>
            <span
              className="metric-v"
              style={{
                color:
                  marketState?.status === 2
                    ? marketState.lateSettled
                      ? "var(--crimson)"
                      : "var(--ice)"
                    : "var(--emerald)",
              }}
            >
              {marketState?.status === 2
                ? marketState.lateSettled
                  ? `LATE SETTLED (drift ${marketState.settlementDriftSecs}s)`
                  : `SETTLED (drift ${marketState.settlementDriftSecs}s)`
                : "ACTIVE"}
            </span>
          </div>
        </div>
      </nav>

      {/* Transaction Status Banner */}
      {statusBanner && (
        <div
          className={`tx-banner ${statusBanner.kind === "error" ? "error" : ""}`}
          id="tx-status-banner"
        >
          <span>{statusBanner.text}</span>
          {statusBanner.txSig && (
            <a
              id="last-tx-link"
              className="mono"
              href={explorerTxUrl(statusBanner.txSig)}
              target="_blank"
              rel="noreferrer"
            >
              Solscan Devnet Tx: {shortAddr(statusBanner.txSig)} ↗
            </a>
          )}
        </div>
      )}

      {/* Three-Column Institutional Desk */}
      <main className="desk-grid">
        {/* MODULE 1: TRADE TICKET */}
        <section className="panel" id="trade-ticket-panel">
          <div className="panel-header">
            <span className="panel-title">1. Execution Ticket</span>
            <span className="mono" style={{ fontSize: 11, color: "var(--text-muted)" }}>
              Min Qty: {marketState?.minOrderQty ?? 1}
            </span>
          </div>

          <div className="panel-body">
            {/* Connected Wallet Balances + 1-Click Judge Devnet Test USDC Faucet */}
            <div className="summary-box">
              <div className="summary-row">
                <span>Devnet Test USDC</span>
                <strong id="wallet-usdc-balance" className="mono">
                  {connected && marketState
                    ? formatMicroUsdc(marketState.userUsdcMicro, 2)
                    : "0.00"}
                </strong>
              </div>
              <div className="summary-row">
                <span>Token-2022 Strips (Long / Short)</span>
                <span id="wallet-strip-balances">
                  {connected && marketState
                    ? `${marketState.userLongBalance.toString()} L / ${marketState.userShortBalance.toString()} S`
                    : "0 L / 0 S"}
                </span>
              </div>
              {connected && (
                <button
                  id="btn-faucet-usdc"
                  type="button"
                  className={
                    marketState && marketState.userUsdcMicro === 0n
                      ? "action-btn btn-short"
                      : "mini-btn"
                  }
                  style={
                    marketState && marketState.userUsdcMicro === 0n
                      ? { marginTop: 4, padding: "7px 10px", fontSize: 12 }
                      : { marginTop: 4, width: "100%", padding: "6px 10px", fontSize: 11.5 }
                  }
                  disabled={faucetLoading || submitting}
                  onClick={handleFaucet}
                >
                  {faucetLoading
                    ? "Minting 1,000 Test USDC on Devnet..."
                    : "Get 1,000 Test USDC (Devnet)"}
                </button>
              )}
              {connected &&
                ((marketState && marketState.userSolLamports === 0) ||
                  walletClusterWarning ||
                  Boolean(solDripUnavailableMsg)) && (
                  <div
                    id="devnet-cluster-hint"
                    className="disclosure-note"
                    style={{
                      marginTop: 6,
                      borderColor: "rgba(245, 158, 11, 0.45)",
                      background: "rgba(245, 158, 11, 0.08)",
                      color: "#fcd34d",
                      fontSize: 11,
                    }}
                  >
                    {solDripUnavailableMsg ? (
                      <>
                        <strong>Devnet SOL Drip Unavailable:</strong> {solDripUnavailableMsg}{" "}
                        <a
                          href="https://faucet.solana.com"
                          target="_blank"
                          rel="noreferrer"
                          style={{ color: "#fde68a", textDecoration: "underline" }}
                        >
                          https://faucet.solana.com
                        </a>
                      </>
                    ) : (
                      <>
                        <strong>0 Devnet SOL detected:</strong> Clicking{" "}
                        <span className="mono">Get 1,000 Test USDC (Devnet)</span> also sends{" "}
                        <strong>0.025 Devnet SOL</strong> for tx fees &amp; ATA rent. Switch Phantom
                        to Devnet (Settings &gt; Developer Settings &gt; Testnet Mode); if the SOL
                        drip is unavailable, grab Devnet SOL at{" "}
                        <a
                          href="https://faucet.solana.com"
                          target="_blank"
                          rel="noreferrer"
                          style={{ color: "#fde68a", textDecoration: "underline" }}
                        >
                          faucet.solana.com
                        </a>
                        .
                      </>
                    )}
                  </div>
                )}
            </div>

            {/* Ticket Persona Mode Tabs */}
            <div className="seg-tabs" role="tablist">
              <button
                id="ticket-tab-long"
                type="button"
                className={`seg-btn ${ticketTab === "capLong" ? "active-long" : ""}`}
                onClick={() => setTicketTab("capLong")}
              >
                Cap Borrow Cost
              </button>
              <button
                id="ticket-tab-short"
                type="button"
                className={`seg-btn ${ticketTab === "fixedShort" ? "active-short" : ""}`}
                onClick={() => setTicketTab("fixedShort")}
              >
                Fixed-Rate Short
              </button>
              <button
                id="ticket-tab-mint-redeem"
                type="button"
                className={`seg-btn ${ticketTab === "mintRedeem" ? "active-neutral" : ""}`}
                onClick={() => setTicketTab("mintRedeem")}
              >
                Mint / Redeem
              </button>
            </div>

            {marketState?.status === 2 ? (
              <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                <div className="disclosure-note">
                  <strong>
                    {marketState.lateSettled
                      ? `Late settled at epoch end within recorded drift (${marketState.settlementDriftSecs}s)`
                      : `Settled at epoch end within recorded drift (${marketState.settlementDriftSecs}s)`}
                  </strong>
                  : Rate Long pays{" "}
                  <span className="mono">${formatMicroUsdc(marketState.payoutLongMicroUsdc)}</span>{" "}
                  and Rate Short pays{" "}
                  <span className="mono">${formatMicroUsdc(marketState.payoutShortMicroUsdc)}</span>{" "}
                  per contract. New orders/mints are closed; strip redemptions, order cancellations,
                  and claim sweeps remain permanently unlocked.
                </div>
                <button
                  type="button"
                  className="action-btn btn-long"
                  disabled={!connected || submitting || (marketState.userLongBalance ?? 0n) === 0n}
                  onClick={() => handleRedeemSettled("long")}
                >
                  Redeem {marketState.userLongBalance.toString()} Rate Long
                </button>
                <button
                  type="button"
                  className="action-btn btn-short"
                  disabled={!connected || submitting || (marketState.userShortBalance ?? 0n) === 0n}
                  onClick={() => handleRedeemSettled("short")}
                >
                  Redeem {marketState.userShortBalance.toString()} Rate Short
                </button>
              </div>
            ) : ticketTab === "mintRedeem" ? (
              <>
                <div className="seg-tabs" style={{ gridTemplateColumns: "1fr 1fr" }}>
                  <button
                    type="button"
                    className={`seg-btn ${csMode === "mint" ? "active-neutral" : ""}`}
                    onClick={() => setCsMode("mint")}
                  >
                    Mint Complete Set
                  </button>
                  <button
                    type="button"
                    className={`seg-btn ${csMode === "redeem" ? "active-neutral" : ""}`}
                    onClick={() => setCsMode("redeem")}
                  >
                    Redeem Complete Set
                  </button>
                </div>

                <div className="field-group">
                  <div className="field-label-row">
                    <label htmlFor="input-order-qty">Complete Sets (1 Long + 1 Short each)</label>
                  </div>
                  <div className="input-box">
                    <input
                      id="input-order-qty"
                      type="number"
                      min="1"
                      step="1"
                      value={qtyStr}
                      onChange={(e) => setQtyStr(e.target.value)}
                    />
                    <span className="input-unit">SETS</span>
                  </div>
                </div>

                <div className="summary-box">
                  <div className="summary-row">
                    <span>Exact Vault Deposit / Release</span>
                    <span>${((parsedQty * rMaxMicro) / 1e6).toFixed(6)} USDC</span>
                  </div>
                  <div className="summary-row">
                    <span>Hedged Perp Notional</span>
                    <span>${((parsedQty * notionalMicro) / 1e6).toLocaleString()}</span>
                  </div>
                </div>

                <button
                  id="btn-submit-trade"
                  type="button"
                  className="action-btn btn-neutral"
                  disabled={!connected || submitting || parsedQty < 1}
                  onClick={handleExecuteTrade}
                >
                  {!connected
                    ? "Connect Wallet to Mint/Redeem"
                    : submitting
                    ? "Submitting..."
                    : csMode === "mint"
                    ? `Mint ${parsedQty} Complete Sets`
                    : `Redeem ${parsedQty} Complete Sets`}
                </button>
              </>
            ) : (
              <>
                {/* Buy / Sell Sub-toggle */}
                <div className="seg-tabs" style={{ gridTemplateColumns: "1fr 1fr" }}>
                  <button
                    type="button"
                    className={`seg-btn ${
                      tradeDirection === "buy"
                        ? ticketTab === "capLong"
                          ? "active-long"
                          : "active-short"
                        : ""
                    }`}
                    onClick={() => setTradeDirection("buy")}
                  >
                    {ticketTab === "capLong" ? "Buy Rate Long (Hedge)" : "Buy Rate Short"}
                  </button>
                  <button
                    type="button"
                    className={`seg-btn ${tradeDirection === "sell" ? "active-neutral" : ""}`}
                    onClick={() => setTradeDirection("sell")}
                  >
                    {ticketTab === "capLong" ? "Sell Rate Long" : "Sell Rate Short"}
                  </button>
                </div>

                <div className="field-group">
                  <div className="field-label-row">
                    <label htmlFor="input-order-qty">Contracts ($100 Notional / Contract)</label>
                    <span className="mono">
                      =${((parsedQty * notionalMicro) / 1e6).toLocaleString()} Perp Notional
                    </span>
                  </div>
                  <div className="input-box">
                    <input
                      id="input-order-qty"
                      type="number"
                      min="1"
                      step="1"
                      value={qtyStr}
                      onChange={(e) => setQtyStr(e.target.value)}
                    />
                    <span className="input-unit">CONTRACTS</span>
                  </div>
                </div>

                <div className="field-group">
                  <div className="field-label-row">
                    <label htmlFor="input-limit-price">
                      Limit Price ({ticketTab === "capLong" ? "Rate Long" : "Rate Short"} USDC)
                    </label>
                    <button
                      id="btn-autofill-best"
                      type="button"
                      className="mini-btn"
                      onClick={() => {
                        if (!marketState) return;
                        if (ticketTab === "capLong" && bestAsk) {
                          setPriceStr((bestAsk.normPriceMicroUsdc / 1e6).toFixed(4));
                        } else if (ticketTab === "fixedShort" && bestBid) {
                          setPriceStr((bestBid.shortPriceMicroUsdc / 1e6).toFixed(4));
                        }
                      }}
                    >
                      Cross Best Quote
                    </button>
                  </div>
                  <div className="input-box">
                    <input
                      id="input-limit-price"
                      type="number"
                      min="0.0001"
                      max={(rMaxMicro - 1) / 1e6}
                      step="0.0001"
                      value={priceStr}
                      onChange={(e) => setPriceStr(e.target.value)}
                    />
                    <span className="input-unit">USDC</span>
                  </div>
                </div>

                <div className="toggle-row">
                  <label className="checkbox-pill">
                    <input
                      type="checkbox"
                      checked={ioc}
                      onChange={(e) => {
                        setIoc(e.target.checked);
                        if (e.target.checked) setPostOnly(false);
                      }}
                    />
                    <span>IOC (Immediate-or-Cancel)</span>
                  </label>
                  <label className="checkbox-pill">
                    <input
                      type="checkbox"
                      checked={postOnly}
                      onChange={(e) => {
                        setPostOnly(e.target.checked);
                        if (e.target.checked) setIoc(false);
                      }}
                    />
                    <span>Post-Only (Maker)</span>
                  </label>
                </div>

                <div className="summary-box">
                  <div className="summary-row">
                    <span>Normalized Rate Long Price</span>
                    <span>${(impliedNormLongMicro / 1e6).toFixed(4)} USDC</span>
                  </div>
                  <div className="summary-row">
                    <span>Implied Fixed Borrow APR</span>
                    <span>{impliedTicketApr.toFixed(2)}% APR</span>
                  </div>
                  <div className="summary-row">
                    <span>Max Upfront USDC Outlay</span>
                    <span>
                      {tradeDirection === "buy"
                        ? `$${((parsedQty * parsedPriceMicro) / 1e6).toFixed(4)} USDC`
                        : `${parsedQty} Strip Tokens`}
                    </span>
                  </div>
                  <div className="summary-row">
                    <span>Max Payout Ceiling (R_max)</span>
                    <span>${((parsedQty * rMaxMicro) / 1e6).toFixed(2)} USDC</span>
                  </div>
                </div>

                <button
                  id="btn-submit-trade"
                  type="button"
                  className={`action-btn ${
                    ticketTab === "capLong" ? "btn-long" : "btn-short"
                  }`}
                  disabled={
                    !connected ||
                    submitting ||
                    parsedQty < (marketState?.minOrderQty ?? 1) ||
                    parsedPriceMicro < 1 ||
                    parsedPriceMicro >= rMaxMicro
                  }
                  onClick={handleExecuteTrade}
                >
                  {!connected
                    ? "Connect Wallet to Trade"
                    : submitting
                    ? "Confirming on Solana Devnet..."
                    : `${tradeDirection === "buy" ? "Buy" : "Sell"} ${parsedQty} ${
                        ticketTab === "capLong" ? "Rate Long" : "Rate Short"
                      }`}
                </button>
              </>
            )}

            {/* Mandatory Economic & Risk Disclosures (Addenda A1, A6, A10) */}
            {ticketTab === "fixedShort" ? (
              <div className="disclosure-note">
                <strong>Approximate Borrow-Fee Beta Hedge (Addendum A6):</strong> Rate Short sells
                the epoch borrow-rate cap in exchange for upfront discount, providing an{" "}
                <strong>approximate borrow-fee beta hedge with disclosed basis risk</strong> — never
                an exact JLP yield lock. Verified mainnet Pool fee split:{" "}
                <span className="mono">75% JLP / 25% protocol (protocolShareBps = 2500)</span>.
              </div>
            ) : (
              <div className="disclosure-note">
                <strong>Scope &amp; Liquidation Disclosure (Addenda A1, A10):</strong> Reads{" "}
                <span className="mono">{manifestEntry.accumulatorScope}</span>.{" "}
                <strong>Zero-liquidation applies strictly to Vise strips</strong>; your underlying
                Jupiter Perps position can still be liquidated before epoch payout. Fixed{" "}
                <span className="mono">$100</span> notional &amp; fixed epoch duration.
              </div>
            )}
          </div>
        </section>

        {/* MODULE 2: UNIFIED ORDER BOOK & ATOMIC MATCH TAPE */}
        <section className="panel" id="orderbook-tape-panel">
          <div className="panel-header">
            <span className="panel-title">2. Unified Normalized CLOB &amp; Match Tape</span>
            <span className="tag tag-boot" title={devnetManifest.wallets.bootstrapQuoterDisclosure}>
              Bootstrap Quoter Active
            </span>
          </div>

          <div className="panel-body">
            <div className="disclosure-note" style={{ fontSize: 11 }}>
              <strong>Reference Bootstrap Liquidity (Addendum A7):</strong> Resting quotes tagged{" "}
              <span className="tag tag-boot">BOOTSTRAP</span> belong to reference quoter{" "}
              <span className="mono">{shortAddr(quoterWallet)}</span> seeded from live mainnet APR,{" "}
              <strong>not organic liquidity</strong>. Crossing opposite USDC bids executes an{" "}
              <strong>Atomic Mint-Match</strong> directly into the settlement vault.
            </div>

            {/* Unified Ladder */}
            <table className="book-table" aria-label="Unified Normalized Order Book">
              <thead>
                <tr>
                  <th>Side / Source</th>
                  <th>Long (USDC)</th>
                  <th>Short (USDC)</th>
                  <th>Implied APR</th>
                  <th>Qty</th>
                </tr>
              </thead>
              <tbody>
                {(marketState?.asks ? [...marketState.asks].reverse() : []).map((o) => (
                  <tr
                    key={o.orderId}
                    className="book-row"
                    onClick={() => {
                      if (ticketTab === "capLong") {
                        setPriceStr((o.normPriceMicroUsdc / 1e6).toFixed(4));
                      } else if (ticketTab === "fixedShort") {
                        setPriceStr((o.shortPriceMicroUsdc / 1e6).toFixed(4));
                      }
                    }}
                  >
                    <td>
                      <span className="price-ask">ASK</span>{" "}
                      <span style={{ color: "var(--text-muted)", fontSize: 10.5 }}>
                        {o.intent === INTENT_BUY_SHORT ? "(BuyShort)" : "(SellLong)"}
                      </span>{" "}
                      {o.isBootstrapQuoter && <span className="tag tag-boot">BOOTSTRAP</span>}
                    </td>
                    <td className="price-ask">${(o.normPriceMicroUsdc / 1e6).toFixed(4)}</td>
                    <td>${(o.shortPriceMicroUsdc / 1e6).toFixed(4)}</td>
                    <td>{o.impliedAprPct.toFixed(2)}%</td>
                    <td>{o.qtyRemaining}</td>
                  </tr>
                ))}
                {(!marketState || marketState.asks.length === 0) && (
                  <tr>
                    <td colSpan={5} style={{ textAlign: "center", color: "var(--text-muted)" }}>
                      No active resting asks
                    </td>
                  </tr>
                )}
              </tbody>
            </table>

            <div className="spread-strip">
              <span>
                Normalized Space: <span className="mono">[1, {(rMaxMicro - 1).toLocaleString()}] uUSDC</span>
              </span>
              <span>
                Spread:{" "}
                {bestAsk && bestBid
                  ? `$${((bestAsk.normPriceMicroUsdc - bestBid.normPriceMicroUsdc) / 1e6).toFixed(4)} (${(
                      bestAsk.impliedAprPct - bestBid.impliedAprPct
                    ).toFixed(2)}% APR)`
                  : "—"}
              </span>
            </div>

            <table className="book-table" aria-label="Unified Normalized Bids">
              <tbody>
                {(marketState?.bids ?? []).map((o) => (
                  <tr
                    key={o.orderId}
                    className="book-row"
                    onClick={() => {
                      if (ticketTab === "capLong") {
                        setPriceStr((o.normPriceMicroUsdc / 1e6).toFixed(4));
                      } else if (ticketTab === "fixedShort") {
                        setPriceStr((o.shortPriceMicroUsdc / 1e6).toFixed(4));
                      }
                    }}
                  >
                    <td>
                      <span className="price-bid">BID</span>{" "}
                      <span style={{ color: "var(--text-muted)", fontSize: 10.5 }}>
                        {o.intent === INTENT_SELL_SHORT ? "(SellShort)" : "(BuyLong)"}
                      </span>{" "}
                      {o.isBootstrapQuoter && <span className="tag tag-boot">BOOTSTRAP</span>}
                    </td>
                    <td className="price-bid">${(o.normPriceMicroUsdc / 1e6).toFixed(4)}</td>
                    <td>${(o.shortPriceMicroUsdc / 1e6).toFixed(4)}</td>
                    <td>{o.impliedAprPct.toFixed(2)}%</td>
                    <td>{o.qtyRemaining}</td>
                  </tr>
                ))}
                {(!marketState || marketState.bids.length === 0) && (
                  <tr>
                    <td colSpan={5} style={{ textAlign: "center", color: "var(--text-muted)" }}>
                      No active resting bids
                    </td>
                  </tr>
                )}
              </tbody>
            </table>

            {/* Connected Maker Ledger / Resting Orders Controls */}
            {connected && marketState && (marketState.userOrders.length > 0 || hasUserClaimable) && (
              <div className="summary-box">
                <div className="summary-row">
                  <span>Your Claimable Maker Ledger</span>
                  <span style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <span>
                      ${formatMicroUsdc(marketState.userClaimableUsdc, 4)} |{" "}
                      {marketState.userClaimableLong}L | {marketState.userClaimableShort}S
                    </span>
                    {hasUserClaimable && (
                      <button
                        type="button"
                        className="mini-btn"
                        disabled={submitting}
                        onClick={handleClaimProceeds}
                      >
                        Sweep Ledger
                      </button>
                    )}
                  </span>
                </div>
                {marketState.userOrders.map((uo) => (
                  <div key={uo.orderId} className="summary-row">
                    <span>
                      Order #{uo.orderId}: {uo.intentLabel} ({uo.qtyRemaining} @ $
                      {(uo.rawPriceMicroUsdc / 1e6).toFixed(4)})
                    </span>
                    <button
                      type="button"
                      className="mini-btn"
                      disabled={submitting}
                      onClick={() => handleCancelOrder(uo.orderId)}
                    >
                      Cancel
                    </button>
                  </div>
                ))}
              </div>
            )}

            {/* Atomic Execution Tape */}
            <div style={{ marginTop: 4 }}>
              <div
                style={{
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                  marginBottom: 6,
                }}
              >
                <span className="panel-title" style={{ fontSize: 11 }}>
                  On-Chain Execution Tape ({marketState?.totalFills ?? 0} Total Fills)
                </span>
                <span className="mono" style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
                  Mint:{marketState?.mintMatchFills ?? 0} · Merge:{marketState?.mergeMatchFills ?? 0} · Sec:
                  {marketState?.secondaryFills ?? 0}
                </span>
              </div>

              <table className="book-table" id="execution-tape-table">
                <thead>
                  <tr>
                    <th>Engine Badge</th>
                    <th>Long Price</th>
                    <th>APR</th>
                    <th>Qty</th>
                    <th>Taker</th>
                  </tr>
                </thead>
                <tbody>
                  {(marketState?.tape ?? []).slice(0, 8).map((f) => (
                    <tr key={f.seq}>
                      <td>
                        <span
                          className={`tag ${
                            f.matchBadge === "MINT-MATCH"
                              ? "tag-mint"
                              : f.matchBadge === "MERGE-MATCH"
                              ? "tag-merge"
                              : "tag-sec"
                          }`}
                        >
                          {f.matchBadge}
                        </span>
                      </td>
                      <td>${(f.normPriceMicroUsdc / 1e6).toFixed(4)}</td>
                      <td>{f.impliedAprPct.toFixed(2)}%</td>
                      <td>{f.qty}</td>
                      <td>{shortAddr(f.taker)}</td>
                    </tr>
                  ))}
                  {(!marketState || marketState.tape.length === 0) && (
                    <tr>
                      <td colSpan={5} style={{ textAlign: "center", color: "var(--text-muted)" }}>
                        No executions recorded on this market yet
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        </section>

        {/* MODULE 3: LIVE ON-CHAIN SOLVENCY PROOF PANEL */}
        <section className="panel" id="solvency-proof-panel">
          <div className="panel-header">
            <span className="panel-title">3. Live On-Chain Solvency Proof</span>
            <span
              id="solvency-all-pass"
              className={`tag ${
                marketState?.allApplicableInvariantsPass ? "tag-pass" : "tag-warn"
              }`}
            >
              {loading && !marketState
                ? "VERIFYING..."
                : marketState?.allApplicableInvariantsPass
                ? "ALL INVARIANTS EXACT"
                : "CHECKING"}
            </span>
          </div>

          <div className="panel-body">
            <div className="summary-box">
              <div className="summary-row">
                <span>Segregated Settlement Vault</span>
                <span id="solvency-settlement-vault">
                  {marketState
                    ? `${formatMicroUsdc(marketState.settlementVaultBalance, 6)} USDC`
                    : "—"}
                </span>
              </div>
              <div className="summary-row">
                <span>Complete Sets Outstanding</span>
                <span id="solvency-sets-outstanding">
                  {marketState ? marketState.totalSetsOutstanding : "—"}
                </span>
              </div>
              <div className="summary-row">
                <span>CLOB Escrow (USDC | Long | Short)</span>
                <span id="solvency-clob-escrow">
                  {marketState
                    ? `$${formatMicroUsdc(marketState.usdcEscrowBalance, 4)} | ${marketState.longEscrowBalance.toString()}L | ${marketState.shortEscrowBalance.toString()}S`
                    : "—"}
                </span>
              </div>
              <div className="summary-row">
                <span>Opening / Closing Rate (1e9)</span>
                <span>
                  {marketState
                    ? `${marketState.openingRate} / ${
                        marketState.status === 2 ? marketState.closingRate : "Active"
                      }`
                    : "—"}
                </span>
              </div>
              {marketState?.status === 2 && (
                <div className="summary-row">
                  <span>Settlement Timing Telemetry</span>
                  <span
                    style={{
                      color: marketState.lateSettled ? "var(--crimson)" : "var(--emerald)",
                    }}
                  >
                    {marketState.lateSettled
                      ? `Late settled (drift ${marketState.settlementDriftSecs}s)`
                      : `Settled within recorded drift (${marketState.settlementDriftSecs}s)`}
                  </span>
                </div>
              )}
            </div>

            {/* Live Verification of the 5 Invariants */}
            <div className="inv-list">
              {(marketState?.invariants ?? []).map((inv) => (
                <div key={inv.id} className="inv-item">
                  <div className="inv-head">
                    <span className="inv-name">{inv.title}</span>
                    <span
                      className={`tag ${
                        !inv.applicable
                          ? "tag-sec"
                          : inv.exactMatch
                          ? "tag-pass"
                          : "tag-warn"
                      }`}
                    >
                      {!inv.applicable ? "N/A (PHASE)" : inv.exactMatch ? "EXACT (0 ERR)" : "MISMATCH"}
                    </span>
                  </div>
                  <div className="inv-formula">{inv.formula}</div>
                  <div className="inv-values">
                    <span>{inv.lhsRaw}</span>
                    <span>== {inv.rhsRaw}</span>
                  </div>
                </div>
              ))}
            </div>

            {/* Verified On-Chain Solana Explorer Links */}
            <div>
              <div className="panel-title" style={{ fontSize: 11, marginBottom: 6 }}>
                Verified Devnet Accounts &amp; Explorer Links
              </div>
              <div className="explorer-grid">
                {[
                  ["Vise Program", devnetManifest.programs.vise],
                  ["Custody Mirror", manifestEntry.custody],
                  ["RateMarket PDA", manifestEntry.market],
                  ["OrderBook PDA", manifestEntry.orderBook],
                  ["Settlement Vault", manifestEntry.settlementVault],
                  ["USDC Escrow Vault", manifestEntry.usdcEscrowVault],
                  ["Rate Long (T-2022)", manifestEntry.longMint],
                  ["Rate Short (T-2022)", manifestEntry.shortMint],
                ].map(([label, addr]) => (
                  <div key={label} className="explorer-link-row">
                    <span style={{ color: "var(--text-muted)" }}>{label}</span>
                    <a
                      className="mono"
                      href={explorerAccountUrl(addr)}
                      target="_blank"
                      rel="noreferrer"
                    >
                      {shortAddr(addr)} ↗
                    </a>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </section>
      </main>

      {/* Carry Regime & On-Chain Jupiter Jump-Rate Curve Risk Panel */}
      <SqueezePainChart
        custodyKind={selectedMarket === "usdcShorts7d" ? "usdc" : "sol"}
        liveUtilizationPct={
          selectedMarket === "usdcShorts7d"
            ? usdcTel?.utilizationPct
            : solTel?.utilizationPct
        }
        liveAprPct={
          selectedMarket === "usdcShorts7d"
            ? usdcTel?.annualizedBorrowAprPct
            : solTel?.annualizedBorrowAprPct
        }
        lockedLongPriceUsd={midLongUsd}
        notionalUsd={notionalMicro / 1e6}
        capBps={marketState?.capBps ?? manifestEntry.capBps}
        epochDurationSecs={epochDurationSecs}
      />
    </div>
  );
}
