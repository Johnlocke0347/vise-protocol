import * as fs from "fs";
import * as path from "path";
import * as anchor from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, TransactionInstruction } from "@solana/web3.js";
import {
  ASSOCIATED_TOKEN_PROGRAM_ID,
  TOKEN_2022_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import type { Vise } from "../target/types/vise";
import type { ViseCustodyMirror } from "../target/types/vise_custody_mirror";

export const VISE_PROGRAM_ID = new PublicKey("J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK");
export const MIRROR_PROGRAM_ID = new PublicKey("GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6");

export const MAINNET_SOL_CUSTODY = new PublicKey("7xS2gz2bTp3fwCC7knJvUWTEU9Tycczu6VhJYKgi1wdz");
export const MAINNET_USDC_CUSTODY = new PublicKey("G18jKKXQwBbrHeiK3C9MRXhkHsLHf7XgCSisykV46EZa");

export const ADAPTER_JUPITER_MAINNET = 1;
export const ADAPTER_DEVNET_MIRROR = 2;

export const INTENT_BUY_LONG = 0;
export const INTENT_SELL_LONG = 1;
export const INTENT_BUY_SHORT = 2;
export const INTENT_SELL_SHORT = 3;

export const MATCH_SECONDARY = 1;
export const MATCH_MINT = 2;
export const MATCH_MERGE = 3;

export interface MarketPdas {
  market: PublicKey;
  settlementVault: PublicKey;
  longMint: PublicKey;
  shortMint: PublicKey;
  orderBook: PublicKey;
  usdcEscrowVault: PublicKey;
  longEscrowVault: PublicKey;
  shortEscrowVault: PublicKey;
}

export function deriveMirrorPda(authority: PublicKey, canonicalCustody: PublicKey): PublicKey {
  const [pda] = PublicKey.findProgramAddressSync(
    [Buffer.from("custody_mirror"), authority.toBuffer(), canonicalCustody.toBuffer()],
    MIRROR_PROGRAM_ID
  );
  return pda;
}

export function deriveMarketPdas(custody: PublicKey, epochStartSeed: bigint | number): MarketPdas {
  const seedBuf = Buffer.alloc(8);
  seedBuf.writeBigInt64LE(BigInt(epochStartSeed), 0);
  const [market] = PublicKey.findProgramAddressSync(
    [Buffer.from("market"), custody.toBuffer(), seedBuf],
    VISE_PROGRAM_ID
  );
  const [settlementVault] = PublicKey.findProgramAddressSync(
    [Buffer.from("settlement_vault"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  const [longMint] = PublicKey.findProgramAddressSync(
    [Buffer.from("long_mint"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  const [shortMint] = PublicKey.findProgramAddressSync(
    [Buffer.from("short_mint"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  const [orderBook] = PublicKey.findProgramAddressSync(
    [Buffer.from("order_book"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  const [usdcEscrowVault] = PublicKey.findProgramAddressSync(
    [Buffer.from("usdc_escrow_vault"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  const [longEscrowVault] = PublicKey.findProgramAddressSync(
    [Buffer.from("long_escrow_vault"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  const [shortEscrowVault] = PublicKey.findProgramAddressSync(
    [Buffer.from("short_escrow_vault"), market.toBuffer()],
    VISE_PROGRAM_ID
  );
  return {
    market,
    settlementVault,
    longMint,
    shortMint,
    orderBook,
    usdcEscrowVault,
    longEscrowVault,
    shortEscrowVault,
  };
}

export function getPrograms(conn: Connection, signer: Keypair): {
  provider: anchor.AnchorProvider;
  vise: anchor.Program<Vise>;
  mirror: anchor.Program<ViseCustodyMirror>;
} {
  const wallet = new anchor.Wallet(signer);
  const provider = new anchor.AnchorProvider(conn, wallet, {
    commitment: "confirmed",
    preflightCommitment: "confirmed",
  });
  const viseIdl = JSON.parse(
    fs.readFileSync(path.resolve(__dirname, "..", "target", "idl", "vise.json"), "utf-8")
  );
  const mirrorIdl = JSON.parse(
    fs.readFileSync(
      path.resolve(__dirname, "..", "target", "idl", "vise_custody_mirror.json"),
      "utf-8"
    )
  );
  const vise = new anchor.Program<Vise>(viseIdl, provider);
  const mirror = new anchor.Program<ViseCustodyMirror>(mirrorIdl, provider);
  return { provider, vise, mirror };
}

export function getUserMarketTokenAccounts(
  owner: PublicKey,
  usdcMint: PublicKey,
  longMint: PublicKey,
  shortMint: PublicKey,
  payer: PublicKey = owner
): {
  usdcAta: PublicKey;
  longAta: PublicKey;
  shortAta: PublicKey;
  ataInitIxs: TransactionInstruction[];
} {
  const usdcAta = getAssociatedTokenAddressSync(
    usdcMint,
    owner,
    false,
    TOKEN_PROGRAM_ID,
    ASSOCIATED_TOKEN_PROGRAM_ID
  );
  const longAta = getAssociatedTokenAddressSync(
    longMint,
    owner,
    false,
    TOKEN_2022_PROGRAM_ID,
    ASSOCIATED_TOKEN_PROGRAM_ID
  );
  const shortAta = getAssociatedTokenAddressSync(
    shortMint,
    owner,
    false,
    TOKEN_2022_PROGRAM_ID,
    ASSOCIATED_TOKEN_PROGRAM_ID
  );

  const ataInitIxs = [
    createAssociatedTokenAccountIdempotentInstruction(
      payer,
      usdcAta,
      owner,
      usdcMint,
      TOKEN_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    ),
    createAssociatedTokenAccountIdempotentInstruction(
      payer,
      longAta,
      owner,
      longMint,
      TOKEN_2022_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    ),
    createAssociatedTokenAccountIdempotentInstruction(
      payer,
      shortAta,
      owner,
      shortMint,
      TOKEN_2022_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    ),
  ];

  return { usdcAta, longAta, shortAta, ataInitIxs };
}

export function encodeU128LeBytes(val: bigint): number[] {
  const buf = Buffer.alloc(16);
  buf.writeBigUInt64LE(val & 0xffffffffffffffffn, 0);
  buf.writeBigUInt64LE(val >> 64n, 8);
  return Array.from(buf);
}

export function decodeU128LeBytes(bytes: number[] | Uint8Array): bigint {
  const buf = Buffer.from(bytes);
  return buf.readBigUInt64LE(0) | (buf.readBigUInt64LE(8) << 64n);
}
