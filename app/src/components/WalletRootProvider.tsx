"use client";

import React, { useMemo } from "react";
import {
  BaseSignerWalletAdapter,
  SendTransactionOptions,
  WalletName,
  WalletReadyState,
} from "@solana/wallet-adapter-base";
import {
  ConnectionProvider,
  WalletProvider,
} from "@solana/wallet-adapter-react";
import { WalletModalProvider } from "@solana/wallet-adapter-react-ui";
import {
  PhantomWalletAdapter,
  SolflareWalletAdapter,
} from "@solana/wallet-adapter-wallets";
import {
  Connection,
  Keypair,
  PublicKey,
  Transaction,
  VersionedTransaction,
} from "@solana/web3.js";
import "@solana/wallet-adapter-react-ui/styles.css";

declare global {
  interface Window {
    __VISE_E2E_SECRET_KEY__?: number[];
  }
}

/**
 * Standard Signer WalletAdapter activated ONLY when a headless Playwright browser test injects
 * `window.__VISE_E2E_SECRET_KEY__` prior to page load. Production browsers never define this key
 * and see only real installed Wallet Standard / Phantom / Solflare browser extensions.
 */
class InjectedBrowserTestWalletAdapter extends BaseSignerWalletAdapter {
  name = "Vise Browser Wallet" as WalletName<"Vise Browser Wallet">;
  url = "https://solana.com";
  icon =
    "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAzMiAzMiI+PHJlY3Qgd2lkdGg9IjMyIiBoZWlnaHQ9IjMyIiByeD0iNiIgZmlsbD0iIzEwYjk4MSIvPjxwYXRoIGQ9Ik05IDEwSDIzVjE0SDl6TTkgMThIMjNWMjJIOXoiIGZpbGw9IiMwODBhMGUiLz48L3N2Zz4=";
  supportedTransactionVersions = new Set(["legacy", 0] as const);

  private _keypair: Keypair;
  private _connected = false;

  constructor(secretKey: number[]) {
    super();
    this._keypair = Keypair.fromSecretKey(Uint8Array.from(secretKey));
  }

  get connecting(): boolean {
    return false;
  }

  get publicKey(): PublicKey | null {
    return this._connected ? this._keypair.publicKey : null;
  }

  get readyState(): WalletReadyState {
    return WalletReadyState.Installed;
  }

  async connect(): Promise<void> {
    this._connected = true;
    this.emit("connect", this._keypair.publicKey);
  }

  async disconnect(): Promise<void> {
    this._connected = false;
    this.emit("disconnect");
  }

  async sendTransaction<T extends Transaction | VersionedTransaction>(
    transaction: T,
    connection: Connection,
    options?: SendTransactionOptions
  ): Promise<string> {
    if (transaction instanceof Transaction) {
      transaction.feePayer = this._keypair.publicKey;
      const latest = await connection.getLatestBlockhash("confirmed");
      transaction.recentBlockhash = latest.blockhash;
      transaction.partialSign(this._keypair);
      if (options?.signers?.length) {
        transaction.partialSign(...options.signers);
      }
      return await connection.sendRawTransaction(transaction.serialize(), {
        skipPreflight: options?.skipPreflight ?? false,
        preflightCommitment: "confirmed",
      });
    } else {
      transaction.sign([this._keypair, ...(options?.signers ?? [])]);
      return await connection.sendTransaction(transaction, options);
    }
  }

  async signTransaction<T extends Transaction | VersionedTransaction>(
    transaction: T
  ): Promise<T> {
    if (transaction instanceof Transaction) {
      transaction.partialSign(this._keypair);
    } else {
      transaction.sign([this._keypair]);
    }
    return transaction;
  }

  async signAllTransactions<T extends Transaction | VersionedTransaction>(
    transactions: T[]
  ): Promise<T[]> {
    for (const tx of transactions) {
      await this.signTransaction(tx);
    }
    return transactions;
  }
}

export function WalletRootProvider({ children }: { children: React.ReactNode }) {
  const endpoint = useMemo(() => {
    if (typeof window !== "undefined") {
      return `${window.location.origin}/api/rpc/devnet`;
    }
    return "https://api.devnet.solana.com";
  }, []);

  const wallets = useMemo(() => {
    const list: any[] = [
      new PhantomWalletAdapter(),
      new SolflareWalletAdapter(),
    ];
    if (
      process.env.NEXT_PUBLIC_DEVNET_BURNER === "true" &&
      typeof window !== "undefined" &&
      Array.isArray(window.__VISE_E2E_SECRET_KEY__)
    ) {
      list.unshift(new InjectedBrowserTestWalletAdapter(window.__VISE_E2E_SECRET_KEY__));
    }
    return list;
  }, []);

  return (
    <ConnectionProvider endpoint={endpoint} config={{ commitment: "confirmed" }}>
      <WalletProvider wallets={wallets} autoConnect>
        <WalletModalProvider>{children}</WalletModalProvider>
      </WalletProvider>
    </ConnectionProvider>
  );
}
