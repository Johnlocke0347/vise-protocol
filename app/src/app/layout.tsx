import type { Metadata } from "next";
import "./globals.css";
import { WalletRootProvider } from "@/components/WalletRootProvider";

export const metadata: Metadata = {
  title: "Vise Protocol — Perpetual Borrow-Rate Strips on Solana",
  description:
    "Zero-liquidation, fully collateralized Token-2022 borrow-rate strips settled directly against Jupiter Perps Custody state on Solana.",
};

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html lang="en">
      <body>
        <WalletRootProvider>{children}</WalletRootProvider>
      </body>
    </html>
  );
}
