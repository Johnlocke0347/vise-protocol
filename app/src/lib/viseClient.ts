import * as anchor from "@coral-xyz/anchor";
import {
  AccountInfo,
  Connection,
  PublicKey,
  Transaction,
  TransactionInstruction,
} from "@solana/web3.js";
import {
  ASSOCIATED_TOKEN_PROGRAM_ID,
  TOKEN_2022_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  getAssociatedTokenAddressSync,
  unpackAccount,
  unpackMint,
} from "@solana/spl-token";
import viseIdl from "@/data/vise_idl.json";

export const VISE_PROGRAM_ID = new PublicKey("J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK");
export const MIRROR_PROGRAM_ID = new PublicKey("GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6");

export const INTENT_BUY_LONG = 0;
export const INTENT_SELL_LONG = 1;
export const INTENT_BUY_SHORT = 2;
export const INTENT_SELL_SHORT = 3;

export const MATCH_SECONDARY = 1;
export const MATCH_MINT = 2;
export const MATCH_MERGE = 3;

export interface RestingOrderView {
  orderId: number;
  owner: string;
  normPriceMicroUsdc: number;
  shortPriceMicroUsdc: number;
  rawPriceMicroUsdc: number;
  impliedAprPct: number;
  qtyRemaining: number;
  qtyInitial: number;
  escrowedAmount: number;
  intent: number;
  intentLabel: string;
  side: "BID" | "ASK";
  escrowAsset: number;
  isBootstrapQuoter: boolean;
  createdAt: number;
}

export interface FillTapeEntry {
  seq: number;
  maker: string;
  taker: string;
  normPriceMicroUsdc: number;
  shortPriceMicroUsdc: number;
  impliedAprPct: number;
  qty: number;
  timestamp: number;
  matchKind: number;
  matchBadge: "SECONDARY" | "MINT-MATCH" | "MERGE-MATCH";
  takerIntent: number;
  makerIntent: number;
}

export interface InvariantCheck {
  id: string;
  title: string;
  formula: string;
  lhsLabel: string;
  lhsRaw: string;
  rhsLabel: string;
  rhsRaw: string;
  exactMatch: boolean;
  applicable: boolean;
}

export interface LiveMarketState {
  marketPubkey: string;
  orderBookPubkey: string;
  custodyPubkey: string;
  usdcMint: string;
  settlementVault: string;
  longMint: string;
  shortMint: string;
  usdcEscrowVault: string;
  longEscrowVault: string;
  shortEscrowVault: string;

  status: number; // 1 = Active, 2 = Settled
  adapterVersion: number;
  epochStart: number;
  epochEnd: number;
  settledAt: number;
  notionalPerContractMicroUsdc: number;
  capBps: number;
  rMaxMicroUsdc: number;
  minOrderQty: number;
  maxDriftSecs: number;
  settlementDriftSecs: number;
  settlementLagSecs: number;
  lateSettled: boolean;
  openingRate: string;
  closingRate: string;

  totalSetsOutstanding: number;
  remainingLongSupply: number;
  remainingShortSupply: number;
  payoutLongMicroUsdc: number;
  payoutShortMicroUsdc: number;
  keeperBountyLamports: number;
  keeperBountyPaid: number;
  creatorBountyRefunded: number;

  // Live SPL / Token-2022 on-chain balances
  settlementVaultBalance: bigint;
  usdcEscrowBalance: bigint;
  longEscrowBalance: bigint;
  shortEscrowBalance: bigint;
  longMintSupply: bigint;
  shortMintSupply: bigint;

  // Order book & tape
  bids: RestingOrderView[];
  asks: RestingOrderView[];
  tape: FillTapeEntry[];
  totalFills: number;
  secondaryFills: number;
  mintMatchFills: number;
  mergeMatchFills: number;

  // Live verification of the 5 protocol solvency invariants
  invariants: InvariantCheck[];
  allApplicableInvariantsPass: boolean;

  // Connected wallet view
  userSolLamports: number;
  userUsdcMicro: bigint;
  userLongBalance: bigint;
  userShortBalance: bigint;
  userClaimableUsdc: number;
  userClaimableLong: number;
  userClaimableShort: number;
  userOrders: RestingOrderView[];
}

export interface KnownMarketAccounts {
  orderBook: string;
  usdcMint: string;
  settlementVault: string;
  longMint: string;
  shortMint: string;
  usdcEscrowVault: string;
  longEscrowVault: string;
  shortEscrowVault: string;
}

function safeUnpackTokenAmount(
  address: PublicKey,
  info: AccountInfo<Buffer> | null | undefined,
  programId: PublicKey
): bigint {
  if (!info) return 0n;
  try {
    return unpackAccount(address, info, programId).amount;
  } catch {
    return 0n;
  }
}

function decodeU128Le(bytes: number[] | Uint8Array): bigint {
  const b = Uint8Array.from(bytes);
  const view = new DataView(b.buffer, b.byteOffset, 16);
  const lo = view.getBigUint64(0, true);
  const hi = view.getBigUint64(8, true);
  return lo | (hi << 64n);
}

export function intentToLabel(intent: number): string {
  switch (intent) {
    case INTENT_BUY_LONG:
      return "Buy Long";
    case INTENT_SELL_LONG:
      return "Sell Long";
    case INTENT_BUY_SHORT:
      return "Buy Short (Synth Ask)";
    case INTENT_SELL_SHORT:
      return "Sell Short (Synth Bid)";
    default:
      return `Intent ${intent}`;
  }
}

export function computeImpliedAprPct(
  longPriceMicroUsdc: number,
  notionalMicroUsdc: number,
  epochDurationSecs: number
): number {
  const effectiveSecs = epochDurationSecs < 3600 ? 7 * 86_400 : epochDurationSecs;
  if (notionalMicroUsdc <= 0 || effectiveSecs <= 0) return 0;
  return (longPriceMicroUsdc / notionalMicroUsdc) * ((365 * 86_400) / effectiveSecs) * 100;
}

function getReadonlyProgram(conn: Connection): anchor.Program {
  const dummyWallet = {
    publicKey: VISE_PROGRAM_ID,
    signTransaction: async <T,>(tx: T) => tx,
    signAllTransactions: async <T,>(txs: T) => txs,
  };
  const provider = new anchor.AnchorProvider(conn, dummyWallet as any, {
    commitment: "confirmed",
  });
  return new anchor.Program(viseIdl as anchor.Idl, provider);
}

export async function fetchLiveMarketState(
  conn: Connection,
  marketPubkeyStr: string,
  quoterPubkeyStr: string,
  connectedWallet?: PublicKey | null,
  knownAccounts?: KnownMarketAccounts
): Promise<LiveMarketState> {
  const program = getReadonlyProgram(conn);
  const marketPk = new PublicKey(marketPubkeyStr);

  let m: any = null;
  let b: any = null;
  let orderBookPk: PublicKey | null = null;

  let svRaw: AccountInfo<Buffer> | null = null;
  let ueRaw: AccountInfo<Buffer> | null = null;
  let leRaw: AccountInfo<Buffer> | null = null;
  let seRaw: AccountInfo<Buffer> | null = null;
  let lmRaw: AccountInfo<Buffer> | null = null;
  let smRaw: AccountInfo<Buffer> | null = null;

  let userSolLamports = 0;
  let userUsdcMicro = 0n;
  let userLongBalance = 0n;
  let userShortBalance = 0n;
  let usedSingleBatch = false;

  if (knownAccounts) {
    const kOrderBook = new PublicKey(knownAccounts.orderBook);
    const kUsdcMint = new PublicKey(knownAccounts.usdcMint);
    const kSettlementVault = new PublicKey(knownAccounts.settlementVault);
    const kUsdcEscrow = new PublicKey(knownAccounts.usdcEscrowVault);
    const kLongEscrow = new PublicKey(knownAccounts.longEscrowVault);
    const kShortEscrow = new PublicKey(knownAccounts.shortEscrowVault);
    const kLongMint = new PublicKey(knownAccounts.longMint);
    const kShortMint = new PublicKey(knownAccounts.shortMint);

    const pubkeys: PublicKey[] = [
      marketPk,
      kOrderBook,
      kSettlementVault,
      kUsdcEscrow,
      kLongEscrow,
      kShortEscrow,
      kLongMint,
      kShortMint,
    ];

    let kUsdcAta: PublicKey | null = null;
    let kLongAta: PublicKey | null = null;
    let kShortAta: PublicKey | null = null;
    if (connectedWallet) {
      kUsdcAta = getAssociatedTokenAddressSync(kUsdcMint, connectedWallet, true, TOKEN_PROGRAM_ID);
      kLongAta = getAssociatedTokenAddressSync(kLongMint, connectedWallet, true, TOKEN_2022_PROGRAM_ID);
      kShortAta = getAssociatedTokenAddressSync(kShortMint, connectedWallet, true, TOKEN_2022_PROGRAM_ID);
      pubkeys.push(connectedWallet, kUsdcAta, kLongAta, kShortAta);
    }

    const infos = await conn.getMultipleAccountsInfo(pubkeys, "confirmed");
    if (!infos[0] || !infos[1]) {
      throw new Error(`Market or OrderBook account not found (${marketPubkeyStr})`);
    }
    m = program.coder.accounts.decode("rateMarket", infos[0].data);
    b = program.coder.accounts.decode("orderBook", infos[1].data);
    orderBookPk = m.orderBook;

    const allMatch =
      m.orderBook.equals(kOrderBook) &&
      m.usdcMint.equals(kUsdcMint) &&
      m.settlementVault.equals(kSettlementVault) &&
      m.longMint.equals(kLongMint) &&
      m.shortMint.equals(kShortMint) &&
      b.usdcEscrowVault.equals(kUsdcEscrow) &&
      b.longEscrowVault.equals(kLongEscrow) &&
      b.shortEscrowVault.equals(kShortEscrow);

    if (allMatch) {
      svRaw = infos[2];
      ueRaw = infos[3];
      leRaw = infos[4];
      seRaw = infos[5];
      lmRaw = infos[6];
      smRaw = infos[7];
      if (connectedWallet && kUsdcAta && kLongAta && kShortAta) {
        userSolLamports = infos[8]?.lamports ?? 0;
        userUsdcMicro = safeUnpackTokenAmount(kUsdcAta, infos[9], TOKEN_PROGRAM_ID);
        userLongBalance = safeUnpackTokenAmount(kLongAta, infos[10], TOKEN_2022_PROGRAM_ID);
        userShortBalance = safeUnpackTokenAmount(kShortAta, infos[11], TOKEN_2022_PROGRAM_ID);
      }
      usedSingleBatch = true;
    }
  }

  if (!usedSingleBatch) {
    if (!m || !b) {
      const derivedOrderBook = PublicKey.findProgramAddressSync(
        [Buffer.from("order_book"), marketPk.toBuffer()],
        VISE_PROGRAM_ID
      )[0];
      const coreInfos = await conn.getMultipleAccountsInfo([marketPk, derivedOrderBook], "confirmed");
      if (!coreInfos[0]) {
        throw new Error(`RateMarket account not found (${marketPubkeyStr})`);
      }
      m = program.coder.accounts.decode("rateMarket", coreInfos[0].data);
      orderBookPk = m.orderBook;
      if (orderBookPk!.equals(derivedOrderBook) && coreInfos[1]) {
        b = program.coder.accounts.decode("orderBook", coreInfos[1].data);
      } else {
        const obInfos = await conn.getMultipleAccountsInfo([orderBookPk!], "confirmed");
        if (!obInfos[0]) {
          throw new Error(`OrderBook account not found (${orderBookPk!.toBase58()})`);
        }
        b = program.coder.accounts.decode("orderBook", obInfos[0].data);
      }
    }

    const batchPubkeys: PublicKey[] = [
      m.settlementVault,
      b.usdcEscrowVault,
      b.longEscrowVault,
      b.shortEscrowVault,
      m.longMint,
      m.shortMint,
    ];
    let usdcAta: PublicKey | null = null;
    let longAta: PublicKey | null = null;
    let shortAta: PublicKey | null = null;
    if (connectedWallet) {
      usdcAta = getAssociatedTokenAddressSync(m.usdcMint, connectedWallet, true, TOKEN_PROGRAM_ID);
      longAta = getAssociatedTokenAddressSync(m.longMint, connectedWallet, true, TOKEN_2022_PROGRAM_ID);
      shortAta = getAssociatedTokenAddressSync(m.shortMint, connectedWallet, true, TOKEN_2022_PROGRAM_ID);
      batchPubkeys.push(connectedWallet, usdcAta, longAta, shortAta);
    }

    const batchInfos = await conn.getMultipleAccountsInfo(batchPubkeys, "confirmed");
    svRaw = batchInfos[0];
    ueRaw = batchInfos[1];
    leRaw = batchInfos[2];
    seRaw = batchInfos[3];
    lmRaw = batchInfos[4];
    smRaw = batchInfos[5];
    if (connectedWallet && usdcAta && longAta && shortAta) {
      userSolLamports = batchInfos[6]?.lamports ?? 0;
      userUsdcMicro = safeUnpackTokenAmount(usdcAta, batchInfos[7], TOKEN_PROGRAM_ID);
      userLongBalance = safeUnpackTokenAmount(longAta, batchInfos[8], TOKEN_2022_PROGRAM_ID);
      userShortBalance = safeUnpackTokenAmount(shortAta, batchInfos[9], TOKEN_2022_PROGRAM_ID);
    }
  }

  if (!svRaw || !ueRaw || !leRaw || !seRaw || !lmRaw || !smRaw || !orderBookPk) {
    throw new Error(`Missing vault or mint accounts for market ${marketPubkeyStr}`);
  }

  const svAcc = unpackAccount(m.settlementVault, svRaw, TOKEN_PROGRAM_ID);
  const ueAcc = unpackAccount(b.usdcEscrowVault, ueRaw, TOKEN_PROGRAM_ID);
  const leAcc = unpackAccount(b.longEscrowVault, leRaw, TOKEN_2022_PROGRAM_ID);
  const seAcc = unpackAccount(b.shortEscrowVault, seRaw, TOKEN_2022_PROGRAM_ID);
  const lmInfo = unpackMint(m.longMint, lmRaw, TOKEN_2022_PROGRAM_ID);
  const smInfo = unpackMint(m.shortMint, smRaw, TOKEN_2022_PROGRAM_ID);

  const epochStart = Number(m.epochStart.toString());
  const epochEnd = Number(m.epochEnd.toString());
  const durationSecs = Math.max(1, epochEnd - epochStart);
  const notional = Number(m.notionalPerContract.toString());
  const rMax = Number(m.rMax.toString());

  const activeOrders: RestingOrderView[] = [];
  let ordUsdcSum = 0n;
  let ordLongSum = 0n;
  let ordShortSum = 0n;

  for (const s of b.orders as any[]) {
    if (s.active === 1) {
      const normP = Number(s.normPrice.toString());
      const escAmt = BigInt(s.escrowedAmount.toString());
      if (s.escrowAsset === 0) ordUsdcSum += escAmt;
      else if (s.escrowAsset === 1) ordLongSum += escAmt;
      else if (s.escrowAsset === 2) ordShortSum += escAmt;

      const ownerStr = s.owner.toBase58();
      activeOrders.push({
        orderId: Number(s.orderId.toString()),
        owner: ownerStr,
        normPriceMicroUsdc: normP,
        shortPriceMicroUsdc: rMax - normP,
        rawPriceMicroUsdc: Number(s.rawPrice.toString()),
        impliedAprPct: computeImpliedAprPct(normP, notional, durationSecs),
        qtyRemaining: Number(s.qtyRemaining.toString()),
        qtyInitial: Number(s.qtyInitial.toString()),
        escrowedAmount: Number(escAmt),
        intent: s.intent,
        intentLabel: intentToLabel(s.intent),
        side: s.side === 0 ? "BID" : "ASK",
        escrowAsset: s.escrowAsset,
        isBootstrapQuoter: ownerStr === quoterPubkeyStr,
        createdAt: Number(s.createdAt.toString()),
      });
    }
  }

  const bids = activeOrders
    .filter((o) => o.side === "BID")
    .sort((x, y) => y.normPriceMicroUsdc - x.normPriceMicroUsdc || x.orderId - y.orderId);
  const asks = activeOrders
    .filter((o) => o.side === "ASK")
    .sort((x, y) => x.normPriceMicroUsdc - y.normPriceMicroUsdc || x.orderId - y.orderId);

  let ledUsdcSum = 0n;
  let ledLongSum = 0n;
  let ledShortSum = 0n;
  let userClaimableUsdc = 0;
  let userClaimableLong = 0;
  let userClaimableShort = 0;

  for (const le of b.ledger as any[]) {
    if (le.active === 1) {
      const cu = BigInt(le.claimableUsdc.toString());
      const cl = BigInt(le.claimableLong.toString());
      const cs = BigInt(le.claimableShort.toString());
      ledUsdcSum += cu;
      ledLongSum += cl;
      ledShortSum += cs;
      if (connectedWallet && le.owner.equals(connectedWallet)) {
        userClaimableUsdc = Number(cu);
        userClaimableLong = Number(cl);
        userClaimableShort = Number(cs);
      }
    }
  }

  const tape: FillTapeEntry[] = [];
  for (const rec of b.tape as any[]) {
    if (rec.active === 1) {
      const normP = Number(rec.normPrice.toString());
      const mk = rec.matchKind;
      tape.push({
        seq: Number(rec.seq.toString()),
        maker: rec.maker.toBase58(),
        taker: rec.taker.toBase58(),
        normPriceMicroUsdc: normP,
        shortPriceMicroUsdc: rMax - normP,
        impliedAprPct: computeImpliedAprPct(normP, notional, durationSecs),
        qty: Number(rec.qty.toString()),
        timestamp: Number(rec.timestamp.toString()),
        matchKind: mk,
        matchBadge:
          mk === MATCH_MINT ? "MINT-MATCH" : mk === MATCH_MERGE ? "MERGE-MATCH" : "SECONDARY",
        takerIntent: rec.takerIntent,
        makerIntent: rec.makerIntent,
      });
    }
  }
  tape.sort((x, y) => y.seq - x.seq);

  const setsOut = BigInt(m.totalSetsOutstanding.toString());
  const rMaxBig = BigInt(rMax);
  const pLongBig = BigInt(m.payoutLong.toString());
  const pShortBig = BigInt(m.payoutShort.toString());
  const isActive = m.status === 1;
  const isSettled = m.status === 2;

  const inv1Lhs = svAcc.amount;
  const inv1Rhs = rMaxBig * setsOut;
  const inv2Exact = lmInfo.supply === setsOut && smInfo.supply === setsOut;
  const inv3Lhs = svAcc.amount;
  const inv3Rhs = lmInfo.supply * pLongBig + smInfo.supply * pShortBig;
  const inv4UsdcExact = ueAcc.amount === ordUsdcSum + ledUsdcSum;
  const inv4LongExact = leAcc.amount === ordLongSum + ledLongSum;
  const inv4ShortExact = seAcc.amount === ordShortSum + ledShortSum;
  const inv5Exact = pLongBig + pShortBig === rMaxBig;

  const invariants: InvariantCheck[] = [
    {
      id: "inv1",
      title: "1. Pre-Settlement Vault Exactness",
      formula: "settlement_vault == R_max * total_sets_outstanding",
      lhsLabel: "Settlement Vault (uUSDC)",
      lhsRaw: inv1Lhs.toString(),
      rhsLabel: "R_max * Sets (uUSDC)",
      rhsRaw: inv1Rhs.toString(),
      exactMatch: !isActive || inv1Lhs === inv1Rhs,
      applicable: isActive,
    },
    {
      id: "inv2",
      title: "2. Pre-Settlement Strip Supply Symmetry",
      formula: "long_mint.supply == short_mint.supply == total_sets_outstanding",
      lhsLabel: "Long / Short Supply",
      lhsRaw: `${lmInfo.supply.toString()} / ${smInfo.supply.toString()}`,
      rhsLabel: "Sets Outstanding",
      rhsRaw: setsOut.toString(),
      exactMatch: !isActive || inv2Exact,
      applicable: isActive,
    },
    {
      id: "inv3",
      title: "3. Post-Settlement Vault Exactness",
      formula: "settlement_vault == long_supply * P_long + short_supply * P_short",
      lhsLabel: "Settlement Vault (uUSDC)",
      lhsRaw: inv3Lhs.toString(),
      rhsLabel: "Unredeemed Liability (uUSDC)",
      rhsRaw: inv3Rhs.toString(),
      exactMatch: !isSettled || inv3Lhs === inv3Rhs,
      applicable: isSettled,
    },
    {
      id: "inv4",
      title: "4. Three-Vault CLOB Escrow Conservation",
      formula: "escrow_vaults == resting_orders + maker_claim_ledgers (USDC, Long, Short)",
      lhsLabel: "Vaults (uUSDC | L | S)",
      lhsRaw: `${ueAcc.amount.toString()} | ${leAcc.amount.toString()} | ${seAcc.amount.toString()}`,
      rhsLabel: "Orders+Ledger (uUSDC | L | S)",
      rhsRaw: `${(ordUsdcSum + ledUsdcSum).toString()} | ${(ordLongSum + ledLongSum).toString()} | ${(ordShortSum + ledShortSum).toString()}`,
      exactMatch: inv4UsdcExact && inv4LongExact && inv4ShortExact,
      applicable: true,
    },
    {
      id: "inv5",
      title: "5. Zero-Sum Settlement Conservation",
      formula: "payout_long + payout_short == R_max",
      lhsLabel: "P_long + P_short (uUSDC)",
      lhsRaw: isSettled ? `${pLongBig.toString()} + ${pShortBig.toString()} = ${(pLongBig + pShortBig).toString()}` : "Pending expiry",
      rhsLabel: "R_max (uUSDC)",
      rhsRaw: rMaxBig.toString(),
      exactMatch: !isSettled || inv5Exact,
      applicable: isSettled,
    },
  ];

  const userOrders: RestingOrderView[] = connectedWallet
    ? activeOrders.filter((o) => o.owner === connectedWallet.toBase58())
    : [];

  return {
    marketPubkey: marketPk.toBase58(),
    orderBookPubkey: orderBookPk.toBase58(),
    custodyPubkey: m.custody.toBase58(),
    usdcMint: m.usdcMint.toBase58(),
    settlementVault: m.settlementVault.toBase58(),
    longMint: m.longMint.toBase58(),
    shortMint: m.shortMint.toBase58(),
    usdcEscrowVault: b.usdcEscrowVault.toBase58(),
    longEscrowVault: b.longEscrowVault.toBase58(),
    shortEscrowVault: b.shortEscrowVault.toBase58(),

    status: m.status,
    adapterVersion: m.adapterVersion,
    epochStart,
    epochEnd,
    settledAt: Number(m.settledAt.toString()),
    notionalPerContractMicroUsdc: notional,
    capBps: Number(m.capBps.toString()),
    rMaxMicroUsdc: rMax,
    minOrderQty: Number(m.minOrderQty.toString()),
    maxDriftSecs: Number(m.maxDriftSecs.toString()),
    settlementDriftSecs: Number(m.settlementDriftSecs.toString()),
    settlementLagSecs: Number(m.settlementLagSecs.toString()),
    lateSettled: m.lateSettled === 1,
    openingRate: decodeU128Le(m.openingRateLe).toString(),
    closingRate: decodeU128Le(m.closingRateLe).toString(),

    totalSetsOutstanding: Number(setsOut),
    remainingLongSupply: Number(m.remainingLongSupply.toString()),
    remainingShortSupply: Number(m.remainingShortSupply.toString()),
    payoutLongMicroUsdc: Number(pLongBig),
    payoutShortMicroUsdc: Number(pShortBig),
    keeperBountyLamports: Number(m.keeperBountyLamports.toString()),
    keeperBountyPaid: Number(m.keeperBountyPaid.toString()),
    creatorBountyRefunded: Number(m.creatorBountyRefunded.toString()),

    settlementVaultBalance: svAcc.amount,
    usdcEscrowBalance: ueAcc.amount,
    longEscrowBalance: leAcc.amount,
    shortEscrowBalance: seAcc.amount,
    longMintSupply: lmInfo.supply,
    shortMintSupply: smInfo.supply,

    bids,
    asks,
    tape,
    totalFills: Number(b.totalFills.toString()),
    secondaryFills: Number(b.secondaryFills.toString()),
    mintMatchFills: Number(b.mintMatchFills.toString()),
    mergeMatchFills: Number(b.mergeMatchFills.toString()),

    invariants,
    allApplicableInvariantsPass: invariants.every((x) => !x.applicable || x.exactMatch),

    userSolLamports,
    userUsdcMicro,
    userLongBalance,
    userShortBalance,
    userClaimableUsdc,
    userClaimableLong,
    userClaimableShort,
    userOrders,
  };
}

function getUserAtasAndInitIxs(
  owner: PublicKey,
  state: LiveMarketState
): {
  usdcAta: PublicKey;
  longAta: PublicKey;
  shortAta: PublicKey;
  ixs: TransactionInstruction[];
} {
  const usdcMint = new PublicKey(state.usdcMint);
  const longMint = new PublicKey(state.longMint);
  const shortMint = new PublicKey(state.shortMint);

  const usdcAta = getAssociatedTokenAddressSync(
    usdcMint,
    owner,
    true,
    TOKEN_PROGRAM_ID,
    ASSOCIATED_TOKEN_PROGRAM_ID
  );
  const longAta = getAssociatedTokenAddressSync(
    longMint,
    owner,
    true,
    TOKEN_2022_PROGRAM_ID,
    ASSOCIATED_TOKEN_PROGRAM_ID
  );
  const shortAta = getAssociatedTokenAddressSync(
    shortMint,
    owner,
    true,
    TOKEN_2022_PROGRAM_ID,
    ASSOCIATED_TOKEN_PROGRAM_ID
  );

  const ixs = [
    createAssociatedTokenAccountIdempotentInstruction(
      owner,
      usdcAta,
      owner,
      usdcMint,
      TOKEN_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    ),
    createAssociatedTokenAccountIdempotentInstruction(
      owner,
      longAta,
      owner,
      longMint,
      TOKEN_2022_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    ),
    createAssociatedTokenAccountIdempotentInstruction(
      owner,
      shortAta,
      owner,
      shortMint,
      TOKEN_2022_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    ),
  ];
  return { usdcAta, longAta, shortAta, ixs };
}

export async function buildPlaceOrderTx(
  conn: Connection,
  owner: PublicKey,
  state: LiveMarketState,
  params: {
    intent: number;
    priceMicroUsdc: number;
    qty: number;
    ioc: boolean;
    postOnly: boolean;
  }
): Promise<Transaction> {
  const program = getReadonlyProgram(conn);
  const { usdcAta, longAta, shortAta, ixs } = getUserAtasAndInitIxs(owner, state);

  const placeIx = await program.methods
    .placeOrder({
      intent: params.intent,
      price: new anchor.BN(params.priceMicroUsdc),
      qty: new anchor.BN(params.qty),
      ioc: params.ioc,
      postOnly: params.postOnly,
    })
    .accountsStrict({
      taker: owner,
      market: new PublicKey(state.marketPubkey),
      orderBook: new PublicKey(state.orderBookPubkey),
      settlementVault: new PublicKey(state.settlementVault),
      longMint: new PublicKey(state.longMint),
      shortMint: new PublicKey(state.shortMint),
      usdcEscrowVault: new PublicKey(state.usdcEscrowVault),
      longEscrowVault: new PublicKey(state.longEscrowVault),
      shortEscrowVault: new PublicKey(state.shortEscrowVault),
      takerUsdc: usdcAta,
      takerLong: longAta,
      takerShort: shortAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();

  return new Transaction().add(...ixs, placeIx);
}

export async function buildCompleteSetTx(
  conn: Connection,
  owner: PublicKey,
  state: LiveMarketState,
  mode: "mint" | "redeem",
  qty: number
): Promise<Transaction> {
  const program = getReadonlyProgram(conn);
  const { usdcAta, longAta, shortAta, ixs } = getUserAtasAndInitIxs(owner, state);
  const accounts = {
    user: owner,
    market: new PublicKey(state.marketPubkey),
    settlementVault: new PublicKey(state.settlementVault),
    longMint: new PublicKey(state.longMint),
    shortMint: new PublicKey(state.shortMint),
    userUsdc: usdcAta,
    userLong: longAta,
    userShort: shortAta,
    tokenProgram: TOKEN_PROGRAM_ID,
    token2022Program: TOKEN_2022_PROGRAM_ID,
  };
  const ix =
    mode === "mint"
      ? await program.methods.mintCompleteSet(new anchor.BN(qty)).accountsStrict(accounts).instruction()
      : await program.methods.redeemCompleteSet(new anchor.BN(qty)).accountsStrict(accounts).instruction();
  return new Transaction().add(...ixs, ix);
}

export async function buildRedeemSettledTx(
  conn: Connection,
  owner: PublicKey,
  state: LiveMarketState,
  leg: "long" | "short",
  qty: number
): Promise<Transaction> {
  const program = getReadonlyProgram(conn);
  const { usdcAta, longAta, shortAta, ixs } = getUserAtasAndInitIxs(owner, state);
  const ix =
    leg === "long"
      ? await program.methods
          .redeemLong(new anchor.BN(qty))
          .accountsStrict({
            user: owner,
            market: new PublicKey(state.marketPubkey),
            settlementVault: new PublicKey(state.settlementVault),
            longMint: new PublicKey(state.longMint),
            userUsdc: usdcAta,
            userLong: longAta,
            tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID,
          })
          .instruction()
      : await program.methods
          .redeemShort(new anchor.BN(qty))
          .accountsStrict({
            user: owner,
            market: new PublicKey(state.marketPubkey),
            settlementVault: new PublicKey(state.settlementVault),
            shortMint: new PublicKey(state.shortMint),
            userUsdc: usdcAta,
            userShort: shortAta,
            tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID,
          })
          .instruction();
  return new Transaction().add(...ixs, ix);
}

export async function buildCancelOrderTx(
  conn: Connection,
  owner: PublicKey,
  state: LiveMarketState,
  orderId: number
): Promise<Transaction> {
  const program = getReadonlyProgram(conn);
  const { usdcAta, longAta, shortAta, ixs } = getUserAtasAndInitIxs(owner, state);
  const ix = await program.methods
    .cancelOrder(new anchor.BN(orderId))
    .accountsStrict({
      owner,
      market: new PublicKey(state.marketPubkey),
      orderBook: new PublicKey(state.orderBookPubkey),
      longMint: new PublicKey(state.longMint),
      shortMint: new PublicKey(state.shortMint),
      usdcEscrowVault: new PublicKey(state.usdcEscrowVault),
      longEscrowVault: new PublicKey(state.longEscrowVault),
      shortEscrowVault: new PublicKey(state.shortEscrowVault),
      ownerUsdc: usdcAta,
      ownerLong: longAta,
      ownerShort: shortAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();
  return new Transaction().add(...ixs, ix);
}

export async function buildClaimProceedsTx(
  conn: Connection,
  owner: PublicKey,
  state: LiveMarketState
): Promise<Transaction> {
  const program = getReadonlyProgram(conn);
  const { usdcAta, longAta, shortAta, ixs } = getUserAtasAndInitIxs(owner, state);
  const ix = await program.methods
    .claimProceeds()
    .accountsStrict({
      owner,
      market: new PublicKey(state.marketPubkey),
      orderBook: new PublicKey(state.orderBookPubkey),
      longMint: new PublicKey(state.longMint),
      shortMint: new PublicKey(state.shortMint),
      usdcEscrowVault: new PublicKey(state.usdcEscrowVault),
      longEscrowVault: new PublicKey(state.longEscrowVault),
      shortEscrowVault: new PublicKey(state.shortEscrowVault),
      ownerUsdc: usdcAta,
      ownerLong: longAta,
      ownerShort: shortAta,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
    })
    .instruction();
  return new Transaction().add(...ixs, ix);
}
