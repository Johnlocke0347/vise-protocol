use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use litesvm::LiteSVM;
use solana_sdk::{
    account::Account as SdkAccount,
    clock::Clock,
    instruction::Instruction,
    program_pack::Pack,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    system_instruction, system_program,
    transaction::Transaction,
};
use spl_token::state::{Account as SplTokenAccountState, Mint as SplMintState};
use spl_token_2022::state::{Account as Token2022AccountState, Mint as Token2022MintState};
use vise::{
    adapters::jupiter::{
        encode_u128_le, ADAPTER_JUPITER_MAINNET, JUPITER_PERPETUALS_PROGRAM_ID,
        OFFSET_CUMULATIVE_INTEREST_RATE, OFFSET_LAST_UPDATE,
    },
    clob::{
        OrderBook, ASSET_LONG, ASSET_SHORT, ASSET_USDC, INTENT_BUY_LONG, INTENT_BUY_SHORT,
        INTENT_SELL_LONG, INTENT_SELL_SHORT, MATCH_MERGE, MATCH_MINT, MATCH_SECONDARY,
        MAX_FILLS_PER_TX, MAX_LEDGER_ENTRIES, MAX_ORDERS, SIDE_ASK, SIDE_BID,
    },
    state::{RateMarket, MARKET_STATUS_ACTIVE, MARKET_STATUS_SETTLED},
    InitializeMarketParams, PlaceOrderParams,
};

const VISE_SO: &[u8] = include_bytes!("../../../target/deploy/vise.so");
const MIRROR_SO: &[u8] = include_bytes!("../../../target/deploy/vise_custody_mirror.so");
const SOL_MAINNET_BYTES: &[u8] = include_bytes!("../../../data/fixtures/sol_custody_mainnet.bin");

fn sol_custody_pubkey() -> Pubkey {
    "7xS2gz2bTp3fwCC7knJvUWTEU9Tycczu6VhJYKgi1wdz"
        .parse()
        .unwrap()
}

#[derive(Clone, Copy)]
struct FullMarketPdas {
    market: Pubkey,
    settlement_vault: Pubkey,
    long_mint: Pubkey,
    short_mint: Pubkey,
    order_book: Pubkey,
    usdc_escrow_vault: Pubkey,
    long_escrow_vault: Pubkey,
    short_escrow_vault: Pubkey,
}

fn derive_full_pdas(custody: &Pubkey, seed: i64) -> FullMarketPdas {
    let (market, _) = Pubkey::find_program_address(
        &[b"market", custody.as_ref(), &seed.to_le_bytes()],
        &vise::ID,
    );
    let (settlement_vault, _) =
        Pubkey::find_program_address(&[b"settlement_vault", market.as_ref()], &vise::ID);
    let (long_mint, _) = Pubkey::find_program_address(&[b"long_mint", market.as_ref()], &vise::ID);
    let (short_mint, _) =
        Pubkey::find_program_address(&[b"short_mint", market.as_ref()], &vise::ID);
    let (order_book, _) =
        Pubkey::find_program_address(&[b"order_book", market.as_ref()], &vise::ID);
    let (usdc_escrow_vault, _) =
        Pubkey::find_program_address(&[b"usdc_escrow_vault", market.as_ref()], &vise::ID);
    let (long_escrow_vault, _) =
        Pubkey::find_program_address(&[b"long_escrow_vault", market.as_ref()], &vise::ID);
    let (short_escrow_vault, _) =
        Pubkey::find_program_address(&[b"short_escrow_vault", market.as_ref()], &vise::ID);
    FullMarketPdas {
        market,
        settlement_vault,
        long_mint,
        short_mint,
        order_book,
        usdc_escrow_vault,
        long_escrow_vault,
        short_escrow_vault,
    }
}

struct Actor {
    kp: Keypair,
    usdc: Pubkey,
    long: Pubkey,
    short: Pubkey,
}

struct ClobHarness {
    svm: LiteSVM,
    payer: Keypair,
    usdc_mint: Pubkey,
}

impl ClobHarness {
    fn new(ts: i64) -> Self {
        let mut svm = LiteSVM::new();
        svm.add_program(vise::ID, VISE_SO).unwrap();
        svm.add_program(vise_custody_mirror::ID, MIRROR_SO).unwrap();

        let mut clock = svm.get_sysvar::<Clock>();
        clock.unix_timestamp = ts;
        svm.set_sysvar::<Clock>(&clock);

        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 500_000_000_000).unwrap();

        let usdc_mint_kp = Keypair::new();
        let mint_rent = svm.minimum_balance_for_rent_exemption(SplMintState::LEN);
        let tx = Transaction::new_signed_with_payer(
            &[
                system_instruction::create_account(
                    &payer.pubkey(),
                    &usdc_mint_kp.pubkey(),
                    mint_rent,
                    SplMintState::LEN as u64,
                    &spl_token::ID,
                ),
                spl_token::instruction::initialize_mint(
                    &spl_token::ID,
                    &usdc_mint_kp.pubkey(),
                    &payer.pubkey(),
                    None,
                    6,
                )
                .unwrap(),
            ],
            Some(&payer.pubkey()),
            &[&payer, &usdc_mint_kp],
            svm.latest_blockhash(),
        );
        svm.send_transaction(tx).unwrap();

        Self {
            svm,
            payer,
            usdc_mint: usdc_mint_kp.pubkey(),
        }
    }

    fn set_time(&mut self, ts: i64) {
        let mut clock = self.svm.get_sysvar::<Clock>();
        clock.unix_timestamp = ts;
        clock.slot += 5;
        self.svm.set_sysvar::<Clock>(&clock);
        self.svm.expire_blockhash();
    }

    fn set_custody(&mut self, pubkey: Pubkey, cum_rate: u128, last_update: i64) {
        let mut data = SOL_MAINNET_BYTES.to_vec();
        data[OFFSET_CUMULATIVE_INTEREST_RATE..OFFSET_CUMULATIVE_INTEREST_RATE + 16]
            .copy_from_slice(&encode_u128_le(cum_rate));
        data[OFFSET_LAST_UPDATE..OFFSET_LAST_UPDATE + 8]
            .copy_from_slice(&last_update.to_le_bytes());
        self.svm
            .set_account(
                pubkey,
                SdkAccount {
                    lamports: 15_000_000,
                    data,
                    owner: JUPITER_PERPETUALS_PROGRAM_ID,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
    }

    fn init_market_and_book(
        &mut self,
        custody: Pubkey,
        seed: i64,
        duration: i64,
        notional: u64,
        cap_bps: u64,
        min_order_qty: u64,
    ) -> FullMarketPdas {
        let pdas = derive_full_pdas(&custody, seed);
        let ix1 = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::InitializeMarket {
                creator: self.payer.pubkey(),
                custody,
                market: pdas.market,
                usdc_mint: self.usdc_mint,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::InitializeMarket {
                params: InitializeMarketParams {
                    epoch_start_seed: seed,
                    epoch_duration_secs: duration,
                    notional_per_contract: notional,
                    cap_bps,
                    min_order_qty,
                    max_drift_secs: 180,
                    keeper_bounty_lamports: 0,
                    adapter_version: ADAPTER_JUPITER_MAINNET,
                },
            }
            .data(),
        };
        let ix2 = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::InitializeOrderBook {
                payer: self.payer.pubkey(),
                market: pdas.market,
                order_book: pdas.order_book,
                usdc_mint: self.usdc_mint,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                usdc_escrow_vault: pdas.usdc_escrow_vault,
                long_escrow_vault: pdas.long_escrow_vault,
                short_escrow_vault: pdas.short_escrow_vault,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::InitializeOrderBook {}.data(),
        };
        self.svm.expire_blockhash();
        self.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ix1, ix2],
                Some(&self.payer.pubkey()),
                &[&self.payer],
                self.svm.latest_blockhash(),
            ))
            .unwrap();
        pdas
    }

    fn create_actor(&mut self, pdas: &FullMarketPdas, initial_usdc: u64) -> Actor {
        let kp = Keypair::new();
        self.svm.airdrop(&kp.pubkey(), 10_000_000_000).unwrap();

        let usdc_kp = Keypair::new();
        let long_kp = Keypair::new();
        let short_kp = Keypair::new();
        let spl_rent = self
            .svm
            .minimum_balance_for_rent_exemption(SplTokenAccountState::LEN);
        let t22_rent = self
            .svm
            .minimum_balance_for_rent_exemption(Token2022AccountState::LEN);

        let mut ixs = vec![
            system_instruction::create_account(
                &self.payer.pubkey(),
                &usdc_kp.pubkey(),
                spl_rent,
                SplTokenAccountState::LEN as u64,
                &spl_token::ID,
            ),
            spl_token::instruction::initialize_account(
                &spl_token::ID,
                &usdc_kp.pubkey(),
                &self.usdc_mint,
                &kp.pubkey(),
            )
            .unwrap(),
            system_instruction::create_account(
                &self.payer.pubkey(),
                &long_kp.pubkey(),
                t22_rent,
                Token2022AccountState::LEN as u64,
                &spl_token_2022::ID,
            ),
            spl_token_2022::instruction::initialize_account3(
                &spl_token_2022::ID,
                &long_kp.pubkey(),
                &pdas.long_mint,
                &kp.pubkey(),
            )
            .unwrap(),
            system_instruction::create_account(
                &self.payer.pubkey(),
                &short_kp.pubkey(),
                t22_rent,
                Token2022AccountState::LEN as u64,
                &spl_token_2022::ID,
            ),
            spl_token_2022::instruction::initialize_account3(
                &spl_token_2022::ID,
                &short_kp.pubkey(),
                &pdas.short_mint,
                &kp.pubkey(),
            )
            .unwrap(),
        ];
        if initial_usdc > 0 {
            ixs.push(
                spl_token::instruction::mint_to(
                    &spl_token::ID,
                    &self.usdc_mint,
                    &usdc_kp.pubkey(),
                    &self.payer.pubkey(),
                    &[],
                    initial_usdc,
                )
                .unwrap(),
            );
        }
        self.svm.expire_blockhash();
        self.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &ixs,
                Some(&self.payer.pubkey()),
                &[&self.payer, &usdc_kp, &long_kp, &short_kp],
                self.svm.latest_blockhash(),
            ))
            .unwrap();

        Actor {
            kp,
            usdc: usdc_kp.pubkey(),
            long: long_kp.pubkey(),
            short: short_kp.pubkey(),
        }
    }

    fn attach_strip_accounts_for_existing_actor(
        &mut self,
        kp_pub: &Pubkey,
        usdc: Pubkey,
        pdas: &FullMarketPdas,
    ) -> (Pubkey, Pubkey) {
        let long_kp = Keypair::new();
        let short_kp = Keypair::new();
        let t22_rent = self
            .svm
            .minimum_balance_for_rent_exemption(Token2022AccountState::LEN);
        let _ = usdc;
        let ixs = vec![
            system_instruction::create_account(
                &self.payer.pubkey(),
                &long_kp.pubkey(),
                t22_rent,
                Token2022AccountState::LEN as u64,
                &spl_token_2022::ID,
            ),
            spl_token_2022::instruction::initialize_account3(
                &spl_token_2022::ID,
                &long_kp.pubkey(),
                &pdas.long_mint,
                kp_pub,
            )
            .unwrap(),
            system_instruction::create_account(
                &self.payer.pubkey(),
                &short_kp.pubkey(),
                t22_rent,
                Token2022AccountState::LEN as u64,
                &spl_token_2022::ID,
            ),
            spl_token_2022::instruction::initialize_account3(
                &spl_token_2022::ID,
                &short_kp.pubkey(),
                &pdas.short_mint,
                kp_pub,
            )
            .unwrap(),
        ];
        self.svm.expire_blockhash();
        self.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &ixs,
                Some(&self.payer.pubkey()),
                &[&self.payer, &long_kp, &short_kp],
                self.svm.latest_blockhash(),
            ))
            .unwrap();
        (long_kp.pubkey(), short_kp.pubkey())
    }

    fn spl_bal(&self, acc: &Pubkey) -> u64 {
        let a = self.svm.get_account(acc).unwrap();
        SplTokenAccountState::unpack(&a.data).unwrap().amount
    }

    fn t22_bal(&self, acc: &Pubkey) -> u64 {
        let a = self.svm.get_account(acc).unwrap();
        Token2022AccountState::unpack(&a.data).unwrap().amount
    }

    fn t22_supply(&self, mint: &Pubkey) -> u64 {
        let a = self.svm.get_account(mint).unwrap();
        Token2022MintState::unpack(&a.data).unwrap().supply
    }

    fn load_market(&self, m: &Pubkey) -> RateMarket {
        let a = self.svm.get_account(m).unwrap();
        let mut s: &[u8] = &a.data;
        RateMarket::try_deserialize(&mut s).unwrap()
    }

    fn load_book(&self, b: &Pubkey) -> OrderBook {
        let a = self.svm.get_account(b).unwrap();
        let mut s: &[u8] = &a.data;
        OrderBook::try_deserialize(&mut s).unwrap()
    }

    fn place_order_ix(pdas: &FullMarketPdas, actor: &Actor, params: PlaceOrderParams) -> Instruction {
        Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::PlaceOrder {
                taker: actor.kp.pubkey(),
                market: pdas.market,
                order_book: pdas.order_book,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                usdc_escrow_vault: pdas.usdc_escrow_vault,
                long_escrow_vault: pdas.long_escrow_vault,
                short_escrow_vault: pdas.short_escrow_vault,
                taker_usdc: actor.usdc,
                taker_long: actor.long,
                taker_short: actor.short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::PlaceOrder { params }.data(),
        }
    }

    fn mint_cs_ix(pdas: &FullMarketPdas, actor: &Actor, qty: u64) -> Instruction {
        Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::MintCompleteSet {
                user: actor.kp.pubkey(),
                market: pdas.market,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                user_usdc: actor.usdc,
                user_long: actor.long,
                user_short: actor.short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::MintCompleteSet { qty }.data(),
        }
    }

    fn redeem_cs_ix(pdas: &FullMarketPdas, actor: &Actor, qty: u64) -> Instruction {
        Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::RedeemCompleteSet {
                user: actor.kp.pubkey(),
                market: pdas.market,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                user_usdc: actor.usdc,
                user_long: actor.long,
                user_short: actor.short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::RedeemCompleteSet { qty }.data(),
        }
    }

    fn cancel_ix(pdas: &FullMarketPdas, actor: &Actor, order_id: u64) -> Instruction {
        Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::CancelOrder {
                owner: actor.kp.pubkey(),
                market: pdas.market,
                order_book: pdas.order_book,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                usdc_escrow_vault: pdas.usdc_escrow_vault,
                long_escrow_vault: pdas.long_escrow_vault,
                short_escrow_vault: pdas.short_escrow_vault,
                owner_usdc: actor.usdc,
                owner_long: actor.long,
                owner_short: actor.short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::CancelOrder { order_id }.data(),
        }
    }

    fn claim_ix(pdas: &FullMarketPdas, actor: &Actor) -> Instruction {
        Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::ClaimProceeds {
                owner: actor.kp.pubkey(),
                market: pdas.market,
                order_book: pdas.order_book,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                usdc_escrow_vault: pdas.usdc_escrow_vault,
                long_escrow_vault: pdas.long_escrow_vault,
                short_escrow_vault: pdas.short_escrow_vault,
                owner_usdc: actor.usdc,
                owner_long: actor.long,
                owner_short: actor.short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::ClaimProceeds {}.data(),
        }
    }

    fn claim_for_ix(pdas: &FullMarketPdas, caller: &Pubkey, owner: &Actor) -> Instruction {
        Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::ClaimFor {
                caller: *caller,
                owner: owner.kp.pubkey(),
                market: pdas.market,
                order_book: pdas.order_book,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                usdc_escrow_vault: pdas.usdc_escrow_vault,
                long_escrow_vault: pdas.long_escrow_vault,
                short_escrow_vault: pdas.short_escrow_vault,
                owner_usdc: owner.usdc,
                owner_long: owner.long,
                owner_short: owner.short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::ClaimFor {}.data(),
        }
    }

    /// Asserts all 5 exact integer solvency & conservation invariants (+ uncrossed book invariant)
    /// directly against live SPL Token and Token-2022 account bytes in LiteSVM.
    fn assert_all_five_invariants(&self, pdas: &FullMarketPdas, ctx_label: &str) {
        let m = self.load_market(&pdas.market);
        let b = self.load_book(&pdas.order_book);

        let settlement_bal = self.spl_bal(&pdas.settlement_vault);
        let usdc_escrow_bal = self.spl_bal(&pdas.usdc_escrow_vault);
        let long_escrow_bal = self.t22_bal(&pdas.long_escrow_vault);
        let short_escrow_bal = self.t22_bal(&pdas.short_escrow_vault);
        let long_supply = self.t22_supply(&pdas.long_mint);
        let short_supply = self.t22_supply(&pdas.short_mint);

        if m.status == MARKET_STATUS_ACTIVE {
            // Invariant 1: Pre-Settlement Settlement Vault Exactness
            assert_eq!(
                settlement_bal,
                m.r_max * m.total_sets_outstanding,
                "[{ctx_label}] Invariant 1 failed"
            );
            // Invariant 2: Pre-Settlement Supply Exactness
            assert_eq!(
                long_supply, m.total_sets_outstanding,
                "[{ctx_label}] Invariant 2 (long supply) failed"
            );
            assert_eq!(
                short_supply, m.total_sets_outstanding,
                "[{ctx_label}] Invariant 2 (short supply) failed"
            );
            assert_eq!(m.remaining_long_supply, long_supply);
            assert_eq!(m.remaining_short_supply, short_supply);
        } else if m.status == MARKET_STATUS_SETTLED {
            // Invariant 5: Zero-Sum Settlement Conservation
            assert_eq!(
                m.payout_long + m.payout_short,
                m.r_max,
                "[{ctx_label}] Invariant 5 failed"
            );
            assert_eq!(m.remaining_long_supply, long_supply);
            assert_eq!(m.remaining_short_supply, short_supply);
            // Invariant 3: Post-Settlement Vault Exactness
            assert_eq!(
                settlement_bal,
                long_supply * m.payout_long + short_supply * m.payout_short,
                "[{ctx_label}] Invariant 3 failed"
            );
        }

        // Invariant 4: CLOB Escrow Conservation across all 3 vaults (active AND settled)
        let mut ord_usdc = 0u64;
        let mut ord_long = 0u64;
        let mut ord_short = 0u64;
        let mut max_bid: Option<u64> = None;
        let mut min_ask: Option<u64> = None;

        for slot in b.orders.iter() {
            if slot.active == 1 {
                assert!(slot.qty_remaining > 0);
                match slot.escrow_asset {
                    ASSET_USDC => ord_usdc += slot.escrowed_amount,
                    ASSET_LONG => ord_long += slot.escrowed_amount,
                    ASSET_SHORT => ord_short += slot.escrowed_amount,
                    _ => panic!("invalid escrow_asset"),
                }
                if slot.side == SIDE_BID {
                    max_bid = Some(max_bid.map_or(slot.norm_price, |x| x.max(slot.norm_price)));
                } else if slot.side == SIDE_ASK {
                    min_ask = Some(min_ask.map_or(slot.norm_price, |x| x.min(slot.norm_price)));
                }
            }
        }

        if let (Some(bid), Some(ask)) = (max_bid, min_ask) {
            assert!(
                bid < ask,
                "[{ctx_label}] Crossed book detected: max_bid={bid} >= min_ask={ask}"
            );
        }

        let mut led_usdc = 0u64;
        let mut led_long = 0u64;
        let mut led_short = 0u64;
        for entry in b.ledger.iter() {
            if entry.active == 1 {
                led_usdc += entry.claimable_usdc;
                led_long += entry.claimable_long;
                led_short += entry.claimable_short;
                assert!(
                    entry.active_order_count > 0
                        || entry.claimable_usdc > 0
                        || entry.claimable_long > 0
                        || entry.claimable_short > 0,
                    "[{ctx_label}] Empty zombie ledger slot found"
                );
            }
        }

        assert_eq!(
            usdc_escrow_bal,
            ord_usdc + led_usdc,
            "[{ctx_label}] Invariant 4 (USDC escrow) failed"
        );
        assert_eq!(
            long_escrow_bal,
            ord_long + led_long,
            "[{ctx_label}] Invariant 4 (Long escrow) failed"
        );
        assert_eq!(
            short_escrow_bal,
            ord_short + led_short,
            "[{ctx_label}] Invariant 4 (Short escrow) failed"
        );
        assert_eq!(usdc_escrow_bal, b.total_escrowed_usdc);
        assert_eq!(long_escrow_bal, b.total_escrowed_long);
        assert_eq!(short_escrow_bal, b.total_escrowed_short);
    }
}

#[test]
fn all_eight_match_combinations_and_post_settlement_unwind_drain_all_vaults_to_zero() {
    let start_ts = 1_820_000_000i64;
    let mut h = ClobHarness::new(start_ts);
    let custody = sol_custody_pubkey();
    h.set_custody(custody, 1_000_000_000, start_ts);

    // $100 notional, 150 bps cap -> r_max = 1_500_000 uUSDC ($1.50)
    let pdas = h.init_market_and_book(custody, start_ts, 3600, 100_000_000, 150, 1);
    let maker = h.create_actor(&pdas, 500_000_000);
    let taker = h.create_actor(&pdas, 500_000_000);

    // Seed strip inventory via Mint-Matches first!
    // Pair 5 (Atomic Mint-Match): Maker BuyShort($1.25 -> Ask Long $0.25) x Taker BuyLong($0.30 -> fills at $0.25!)
    let tx_m5_rest = Transaction::new_signed_with_payer(
        &[ClobHarness::place_order_ix(
            &pdas,
            &maker,
            PlaceOrderParams {
                intent: INTENT_BUY_SHORT,
                price: 1_250_000,
                qty: 20,
                ioc: false,
                post_only: true,
            },
        )],
        Some(&maker.kp.pubkey()),
        &[&maker.kp],
        h.svm.latest_blockhash(),
    );
    h.svm.send_transaction(tx_m5_rest).unwrap();
    h.assert_all_five_invariants(&pdas, "after_pair5_rest");

    let taker_usdc_pre = h.spl_bal(&taker.usdc);
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &taker,
                PlaceOrderParams {
                    intent: INTENT_BUY_LONG,
                    price: 300_000, // willing to pay $0.30, must fill at maker's $0.25!
                    qty: 20,
                    ioc: true,
                    post_only: false,
                },
            )],
            Some(&taker.kp.pubkey()),
            &[&taker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    assert_eq!(taker_usdc_pre - h.spl_bal(&taker.usdc), 20 * 250_000); // exact maker price!
    assert_eq!(h.t22_bal(&taker.long), 20);
    h.assert_all_five_invariants(&pdas, "after_pair5_mint_match");

    // Maker claims 20 Short from Pair 5
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::claim_ix(&pdas, &maker)],
            Some(&maker.kp.pubkey()),
            &[&maker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    assert_eq!(h.t22_bal(&maker.short), 20);

    // Pair 6 (Atomic Mint-Match): Maker BuyLong($0.28) x Taker BuyShort($1.25 -> Ask Long $0.25 -> fills at $0.28 => Short $1.22!)
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &maker,
                PlaceOrderParams {
                    intent: INTENT_BUY_LONG,
                    price: 280_000,
                    qty: 20,
                    ioc: false,
                    post_only: true,
                },
            )],
            Some(&maker.kp.pubkey()),
            &[&maker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    let taker_usdc_pre6 = h.spl_bal(&taker.usdc);
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &taker,
                PlaceOrderParams {
                    intent: INTENT_BUY_SHORT,
                    price: 1_250_000, // willing to pay $1.25, fills at $1.50 - $0.28 = $1.22!
                    qty: 20,
                    ioc: true,
                    post_only: false,
                },
            )],
            Some(&taker.kp.pubkey()),
            &[&taker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    assert_eq!(taker_usdc_pre6 - h.spl_bal(&taker.usdc), 20 * 1_220_000);
    assert_eq!(h.t22_bal(&taker.short), 20);
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::claim_ix(&pdas, &maker)],
            Some(&maker.kp.pubkey()),
            &[&maker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    assert_eq!(h.t22_bal(&maker.long), 20);
    h.assert_all_five_invariants(&pdas, "after_pair6_mint_match");

    // Pair 1 (Secondary): Maker SellLong($0.26) x Taker BuyLong($0.27) for 5
    // Pair 2 (Secondary): Maker BuyLong($0.24) x Taker SellLong($0.23) for 5
    // Pair 3 (Secondary): Maker SellShort($1.24 -> Bid Long $0.26) x Taker BuyShort($1.25 -> Ask Long $0.25) for 5
    // Pair 4 (Secondary): Maker BuyShort($1.20 -> Ask Long $0.30) x Taker SellShort($1.19 -> Bid Long $0.31) for 5
    let sec_cases = [
        (INTENT_SELL_LONG, 260_000u64, INTENT_BUY_LONG, 270_000u64),
        (INTENT_BUY_LONG, 240_000, INTENT_SELL_LONG, 230_000),
        (INTENT_SELL_SHORT, 1_240_000, INTENT_BUY_SHORT, 1_250_000),
        (INTENT_BUY_SHORT, 1_200_000, INTENT_SELL_SHORT, 1_190_000),
    ];
    for (idx, (m_int, m_p, t_int, t_p)) in sec_cases.iter().enumerate() {
        let sets_before = h.load_market(&pdas.market).total_sets_outstanding;
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    &maker,
                    PlaceOrderParams {
                        intent: *m_int,
                        price: *m_p,
                        qty: 5,
                        ioc: false,
                        post_only: true,
                    },
                )],
                Some(&maker.kp.pubkey()),
                &[&maker.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    &taker,
                    PlaceOrderParams {
                        intent: *t_int,
                        price: *t_p,
                        qty: 5,
                        ioc: true,
                        post_only: false,
                    },
                )],
                Some(&taker.kp.pubkey()),
                &[&taker.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        assert_eq!(
            h.load_market(&pdas.market).total_sets_outstanding,
            sets_before,
            "Secondary fill {idx} must not touch settlement_vault sets"
        );
        h.assert_all_five_invariants(&pdas, &format!("after_secondary_{idx}"));
    }

    // Pair 7 (Atomic Merge-Match): Maker SellShort($1.20 -> Bid Long $0.30) x Taker SellLong($0.29) for 6 -> burns 6 sets!
    // Pair 8 (Atomic Merge-Match): Maker SellLong($0.25) x Taker SellShort($1.24 -> Bid Long $0.26) for 6 -> burns 6 sets!
    let merge_cases = [
        (INTENT_SELL_SHORT, 1_200_000u64, INTENT_SELL_LONG, 290_000u64),
        (INTENT_SELL_LONG, 250_000, INTENT_SELL_SHORT, 1_240_000),
    ];
    for (idx, (m_int, m_p, t_int, t_p)) in merge_cases.iter().enumerate() {
        let sets_before = h.load_market(&pdas.market).total_sets_outstanding;
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    &maker,
                    PlaceOrderParams {
                        intent: *m_int,
                        price: *m_p,
                        qty: 6,
                        ioc: false,
                        post_only: true,
                    },
                )],
                Some(&maker.kp.pubkey()),
                &[&maker.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    &taker,
                    PlaceOrderParams {
                        intent: *t_int,
                        price: *t_p,
                        qty: 6,
                        ioc: true,
                        post_only: false,
                    },
                )],
                Some(&taker.kp.pubkey()),
                &[&taker.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        assert_eq!(
            h.load_market(&pdas.market).total_sets_outstanding,
            sets_before - 6,
            "Merge-Match {idx} must burn 6 complete sets"
        );
        h.assert_all_five_invariants(&pdas, &format!("after_merge_{idx}"));
    }

    let b_mid = h.load_book(&pdas.order_book);
    assert_eq!(b_mid.mint_match_fills, 2);
    assert_eq!(b_mid.secondary_fills, 4);
    assert_eq!(b_mid.merge_match_fills, 2);
    assert_eq!(b_mid.tape[0].match_kind, MATCH_MINT);
    assert_eq!(b_mid.tape[2].match_kind, MATCH_SECONDARY);
    assert_eq!(b_mid.tape[6].match_kind, MATCH_MERGE);

    // Leave active resting orders across USDC, Long, and Short BEFORE settling!
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[
                ClobHarness::place_order_ix(
                    &pdas,
                    &maker,
                    PlaceOrderParams {
                        intent: INTENT_BUY_LONG,
                        price: 150_000,
                        qty: 3,
                        ioc: false,
                        post_only: true,
                    },
                ),
                ClobHarness::place_order_ix(
                    &pdas,
                    &taker,
                    PlaceOrderParams {
                        intent: INTENT_SELL_LONG,
                        price: 450_000,
                        qty: 2,
                        ioc: false,
                        post_only: true,
                    },
                ),
                ClobHarness::place_order_ix(
                    &pdas,
                    &taker,
                    PlaceOrderParams {
                        intent: INTENT_SELL_SHORT,
                        price: 1_400_000, // Bid Long $0.10
                        qty: 2,
                        ioc: false,
                        post_only: true,
                    },
                ),
            ],
            Some(&h.payer.pubkey()),
            &[&h.payer, &maker.kp, &taker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();

    // Settle market at epoch_end with +8_000_000 rate delta ($0.80 Long / $0.70 Short)
    let end_ts = start_ts + 3600;
    h.set_custody(custody, 1_008_000_000, end_ts);
    h.set_time(end_ts);
    let settle_ix = Instruction {
        program_id: vise::ID,
        accounts: vise::accounts::Settle {
            settler: h.payer.pubkey(),
            market: pdas.market,
            custody,
            creator: h.payer.pubkey(),
        }
        .to_account_metas(None),
        data: vise::instruction::Settle {}.data(),
    };
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[settle_ix],
            Some(&h.payer.pubkey()),
            &[&h.payer],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    h.assert_all_five_invariants(&pdas, "after_settle_with_resting_orders");

    // Cancel all resting orders & claim all maker proceeds AFTER settlement!
    let b_post = h.load_book(&pdas.order_book);
    for slot in b_post.orders.iter() {
        if slot.active == 1 {
            let actor = if slot.owner == maker.kp.pubkey() {
                &maker
            } else {
                &taker
            };
            h.svm.expire_blockhash();
            h.svm
                .send_transaction(Transaction::new_signed_with_payer(
                    &[ClobHarness::cancel_ix(&pdas, actor, slot.order_id)],
                    Some(&actor.kp.pubkey()),
                    &[&actor.kp],
                    h.svm.latest_blockhash(),
                ))
                .unwrap();
        }
    }
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::claim_ix(&pdas, &maker)],
            Some(&maker.kp.pubkey()),
            &[&maker.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    h.assert_all_five_invariants(&pdas, "after_post_settle_cancel_and_claim");

    // Redeem all remaining Long & Short across maker and taker -> ALL FOUR VAULTS DRAIN TO EXACT 0!
    for actor in [&maker, &taker] {
        let l_bal = h.t22_bal(&actor.long);
        let s_bal = h.t22_bal(&actor.short);
        let mut ixs = Vec::new();
        if l_bal > 0 {
            ixs.push(Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::RedeemLong {
                    user: actor.kp.pubkey(),
                    market: pdas.market,
                    settlement_vault: pdas.settlement_vault,
                    long_mint: pdas.long_mint,
                    user_usdc: actor.usdc,
                    user_long: actor.long,
                    token_program: spl_token::ID,
                    token_2022_program: spl_token_2022::ID,
                }
                .to_account_metas(None),
                data: vise::instruction::RedeemLong { qty: l_bal }.data(),
            });
        }
        if s_bal > 0 {
            ixs.push(Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::RedeemShort {
                    user: actor.kp.pubkey(),
                    market: pdas.market,
                    settlement_vault: pdas.settlement_vault,
                    short_mint: pdas.short_mint,
                    user_usdc: actor.usdc,
                    user_short: actor.short,
                    token_program: spl_token::ID,
                    token_2022_program: spl_token_2022::ID,
                }
                .to_account_metas(None),
                data: vise::instruction::RedeemShort { qty: s_bal }.data(),
            });
        }
        if !ixs.is_empty() {
            h.svm.expire_blockhash();
            h.svm
                .send_transaction(Transaction::new_signed_with_payer(
                    &ixs,
                    Some(&actor.kp.pubkey()),
                    &[&actor.kp],
                    h.svm.latest_blockhash(),
                ))
                .unwrap();
        }
    }

    assert_eq!(h.spl_bal(&pdas.settlement_vault), 0);
    assert_eq!(h.spl_bal(&pdas.usdc_escrow_vault), 0);
    assert_eq!(h.t22_bal(&pdas.long_escrow_vault), 0);
    assert_eq!(h.t22_bal(&pdas.short_escrow_vault), 0);
    assert_eq!(h.t22_supply(&pdas.long_mint), 0);
    assert_eq!(h.t22_supply(&pdas.short_mint), 0);
    assert_eq!(h.spl_bal(&maker.usdc) + h.spl_bal(&taker.usdc), 1_000_000_000);
}

#[test]
fn adversarial_clob_and_protocol_security_suite() {
    let start_ts = 1_830_000_000i64;
    let mut h = ClobHarness::new(start_ts);
    let custody = sol_custody_pubkey();
    h.set_custody(custody, 1_000_000_000, start_ts);

    // 1. Forged Custody owner (attacker-owned account containing exact SOL_MAINNET_BYTES) -> REJECTED
    let forged_custody = Pubkey::new_unique();
    h.svm
        .set_account(
            forged_custody,
            SdkAccount {
                lamports: 15_000_000,
                data: SOL_MAINNET_BYTES.to_vec(),
                owner: Pubkey::new_unique(),
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();
    let forged_pdas = derive_full_pdas(&forged_custody, start_ts);
    let forged_init = Instruction {
        program_id: vise::ID,
        accounts: vise::accounts::InitializeMarket {
            creator: h.payer.pubkey(),
            custody: forged_custody,
            market: forged_pdas.market,
            usdc_mint: h.usdc_mint,
            settlement_vault: forged_pdas.settlement_vault,
            long_mint: forged_pdas.long_mint,
            short_mint: forged_pdas.short_mint,
            token_program: spl_token::ID,
            token_2022_program: spl_token_2022::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
        data: vise::instruction::InitializeMarket {
            params: InitializeMarketParams {
                epoch_start_seed: start_ts,
                epoch_duration_secs: 3600,
                notional_per_contract: 100_000_000,
                cap_bps: 150,
                min_order_qty: 5,
                max_drift_secs: 180,
                keeper_bounty_lamports: 0,
                adapter_version: ADAPTER_JUPITER_MAINNET,
            },
        }
        .data(),
    };
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[forged_init],
            Some(&h.payer.pubkey()),
            &[&h.payer],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // Initialize real market with min_order_qty = 5, r_max = 1_500_000
    let pdas = h.init_market_and_book(custody, start_ts, 3600, 100_000_000, 150, 5);
    let alice = h.create_actor(&pdas, 500_000_000);
    let bob = h.create_actor(&pdas, 500_000_000);

    // 2. Zero qty, below min_order_qty, bad prices (0, r_max, r_max+1, u64::MAX), bad intent, ioc+post_only, overflow
    let bad_orders = [
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 250_000, qty: 0, ioc: false, post_only: false },
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 250_000, qty: 4, ioc: false, post_only: false }, // < min_order_qty=5
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 0, qty: 5, ioc: false, post_only: false },
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 1_500_000, qty: 5, ioc: false, post_only: false }, // == r_max
        PlaceOrderParams { intent: INTENT_BUY_SHORT, price: 1_500_001, qty: 5, ioc: false, post_only: false }, // > r_max
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: u64::MAX, qty: 5, ioc: false, post_only: false },
        PlaceOrderParams { intent: 4, price: 250_000, qty: 5, ioc: false, post_only: false },
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 250_000, qty: 5, ioc: true, post_only: true },
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 1_000_000, qty: u64::MAX, ioc: false, post_only: false }, // u64 overflow
    ];
    for bo in bad_orders.iter() {
        h.svm.expire_blockhash();
        assert!(h
            .svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(&pdas, &alice, *bo)],
                Some(&alice.kp.pubkey()),
                &[&alice.kp],
                h.svm.latest_blockhash(),
            ))
            .is_err());
    }
    // MintCompleteSet qty=0 and qty=u64::MAX overflow rejected
    for bad_q in [0u64, u64::MAX] {
        h.svm.expire_blockhash();
        assert!(h
            .svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::mint_cs_ix(&pdas, &alice, bad_q)],
                Some(&alice.kp.pubkey()),
                &[&alice.kp],
                h.svm.latest_blockhash(),
            ))
            .is_err());
    }

    // 3. Post-only crossing & Self-trade block (including behind another maker's partial fill!)
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[
                ClobHarness::place_order_ix(
                    &pdas,
                    &bob,
                    PlaceOrderParams { intent: INTENT_BUY_SHORT, price: 1_260_000, qty: 5, ioc: false, post_only: true }, // Ask Long $0.24
                ),
                ClobHarness::place_order_ix(
                    &pdas,
                    &alice,
                    PlaceOrderParams { intent: INTENT_BUY_SHORT, price: 1_250_000, qty: 5, ioc: false, post_only: true }, // Ask Long $0.25
                ),
            ],
            Some(&h.payer.pubkey()),
            &[&h.payer, &bob.kp, &alice.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();

    // Post-only BuyLong at $0.24 crosses Bob's Ask at $0.24 -> REJECTED
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &alice,
                PlaceOrderParams { intent: INTENT_BUY_LONG, price: 240_000, qty: 5, ioc: false, post_only: true },
            )],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // Alice tries BuyLong at $0.26 for qty=10: 1st fill hits Bob ($0.24, qty=5), 2nd fill hits Alice ($0.25) -> SelfTradeBlocked rolls back entire tx!
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &alice,
                PlaceOrderParams { intent: INTENT_BUY_LONG, price: 260_000, qty: 10, ioc: true, post_only: false },
            )],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());
    // Bob's order is untouched after rollback; unauthorized cancel by Bob on Alice's order_id=2 also fails!
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::cancel_ix(&pdas, &bob, 2)],
            Some(&bob.kp.pubkey()),
            &[&bob.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // Clean up Alice & Bob orders
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[
                ClobHarness::cancel_ix(&pdas, &bob, 1),
                ClobHarness::cancel_ix(&pdas, &alice, 2),
            ],
            Some(&h.payer.pubkey()),
            &[&h.payer, &bob.kp, &alice.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();

    // 4. SPL Token vs Token-2022 mismatch: pass SPL USDC account in place of Token-2022 `taker_long` -> REJECTED!
    let mut mismatch_ix = ClobHarness::place_order_ix(
        &pdas,
        &alice,
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 200_000, qty: 5, ioc: false, post_only: true },
    );
    mismatch_ix.accounts[10].pubkey = alice.usdc; // taker_long replaced with SPL Token account
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[mismatch_ix],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // Pass Token-2022 account in place of SPL `taker_usdc` -> REJECTED!
    let mut mismatch_ix2 = ClobHarness::place_order_ix(
        &pdas,
        &alice,
        PlaceOrderParams { intent: INTENT_BUY_LONG, price: 200_000, qty: 5, ioc: false, post_only: true },
    );
    mismatch_ix2.accounts[9].pubkey = alice.long; // taker_usdc replaced with Token-2022 account
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[mismatch_ix2],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // 5. Ledger-Slot Squatting Defense (MAX_LEDGER_ENTRIES = 16):
    // Create 16 squatters; first test place + cancel auto-eviction, then test unclaimed-proceeds squatting defeated by permissionless `claim_for`!
    let mut squatters: Vec<Actor> = (0..MAX_LEDGER_ENTRIES)
        .map(|_| h.create_actor(&pdas, 50_000_000))
        .collect();

    // 5a: All 16 squatters place & cancel -> all 16 ledger slots auto-evict!
    for (idx, sq) in squatters.iter().enumerate() {
        let oid = h.load_book(&pdas.order_book).next_order_id;
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[
                    ClobHarness::place_order_ix(
                        &pdas,
                        sq,
                        PlaceOrderParams { intent: INTENT_BUY_SHORT, price: 1_250_000, qty: 5, ioc: false, post_only: true },
                    ),
                    ClobHarness::cancel_ix(&pdas, sq, oid),
                ],
                Some(&sq.kp.pubkey()),
                &[&sq.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        assert_eq!(
            h.load_book(&pdas.order_book)
                .ledger
                .iter()
                .filter(|e| e.active == 1)
                .count(),
            0,
            "squatter {idx} ledger slot was not evicted on cancel"
        );
    }

    // 5b: All 16 squatters place resting BuyShort(qty=5) and get Mint-Matched by Bob (in 2 sweeps of 8 fills!),
    // leaving 16 zero-order ledger entries holding unclaimed Short proceeds (`claimable_short = 5`).
    for sq in squatters.iter_mut() {
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    sq,
                    PlaceOrderParams { intent: INTENT_BUY_SHORT, price: 1_250_000, qty: 5, ioc: false, post_only: true },
                )],
                Some(&sq.kp.pubkey()),
                &[&sq.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
    }
    for _ in 0..2 {
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    &bob,
                    PlaceOrderParams { intent: INTENT_BUY_LONG, price: 250_000, qty: 40, ioc: true, post_only: false },
                )],
                Some(&bob.kp.pubkey()),
                &[&bob.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
    }
    assert_eq!(
        h.load_book(&pdas.order_book)
            .ledger
            .iter()
            .filter(|e| e.active == 1)
            .count(),
        16
    );

    // 17th honest maker (Alice) tries to post a resting order -> ClaimLedgerFull!
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &alice,
                PlaceOrderParams { intent: INTENT_BUY_LONG, price: 200_000, qty: 5, ioc: false, post_only: true },
            )],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // Malicious `claim_for` trying to divert squatter[0]'s proceeds into Bob's token accounts MUST FAIL!
    let mut divert_ix = ClobHarness::claim_for_ix(&pdas, &bob.kp.pubkey(), &squatters[0]);
    divert_ix.accounts[10].pubkey = bob.short;
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[divert_ix],
            Some(&bob.kp.pubkey()),
            &[&bob.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // Permissionless `claim_for(squatters[0])` sweeps proceeds strictly to `squatters[0]` and frees the ledger slot!
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::claim_for_ix(
                &pdas,
                &bob.kp.pubkey(),
                &squatters[0],
            )],
            Some(&bob.kp.pubkey()),
            &[&bob.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    assert_eq!(h.t22_bal(&squatters[0].short), 5);

    // Alice's resting order now SUCCEEDS immediately!
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &alice,
                PlaceOrderParams { intent: INTENT_BUY_LONG, price: 200_000, qty: 5, ioc: false, post_only: true },
            )],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    h.assert_all_five_invariants(&pdas, "after_claim_for_anti_squat");

    // 5c: Fill remaining MAX_ORDERS - 1 (15) order slots from Alice -> 17th resting order rejected with OrderBookFull!
    for i in 1..MAX_ORDERS {
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas,
                    &alice,
                    PlaceOrderParams {
                        intent: INTENT_BUY_LONG,
                        price: 100_000 + (i as u64) * 1_000,
                        qty: 5,
                        ioc: false,
                        post_only: true,
                    },
                )],
                Some(&alice.kp.pubkey()),
                &[&alice.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
    }
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &alice,
                PlaceOrderParams {
                    intent: INTENT_BUY_LONG,
                    price: 199_000,
                    qty: 5,
                    ioc: false,
                    post_only: true,
                },
            )],
            Some(&alice.kp.pubkey()),
            &[&alice.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    // 6. Early settle rejected; duplicate settle rejected; post-settlement place_order rejected
    h.set_time(start_ts + 3599);
    let settle_ix = Instruction {
        program_id: vise::ID,
        accounts: vise::accounts::Settle {
            settler: h.payer.pubkey(),
            market: pdas.market,
            custody,
            creator: h.payer.pubkey(),
        }
        .to_account_metas(None),
        data: vise::instruction::Settle {}.data(),
    };
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[settle_ix.clone()],
            Some(&h.payer.pubkey()),
            &[&h.payer],
            h.svm.latest_blockhash(),
        ))
        .is_err());

    h.set_custody(custody, 1_005_000_000, start_ts + 3600);
    h.set_time(start_ts + 3600);
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[settle_ix.clone()],
            Some(&h.payer.pubkey()),
            &[&h.payer],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    h.svm.expire_blockhash();
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[settle_ix],
            Some(&h.payer.pubkey()),
            &[&h.payer],
            h.svm.latest_blockhash(),
        ))
        .is_err());
    assert!(h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas,
                &bob,
                PlaceOrderParams { intent: INTENT_BUY_LONG, price: 200_000, qty: 5, ioc: false, post_only: true },
            )],
            Some(&bob.kp.pubkey()),
            &[&bob.kp],
            h.svm.latest_blockhash(),
        ))
        .is_err());
}

#[test]
fn cu_benchmark_at_8_fills_across_all_match_engines() {
    let start_ts = 1_840_000_000i64;
    let mut h = ClobHarness::new(start_ts);
    let custody = sol_custody_pubkey();

    // Benchmark 1: 8-fill Secondary sweep (`BuyLong` sweeping 8 resting `SellLong`s)
    h.set_custody(custody, 1_000_000_000, start_ts);
    let pdas_sec = h.init_market_and_book(custody, start_ts, 3600, 100_000_000, 150, 1);
    let taker_sec = h.create_actor(&pdas_sec, 500_000_000);
    for i in 0..MAX_FILLS_PER_TX {
        let m = h.create_actor(&pdas_sec, 50_000_000);
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[
                    ClobHarness::mint_cs_ix(&pdas_sec, &m, 5),
                    ClobHarness::place_order_ix(
                        &pdas_sec,
                        &m,
                        PlaceOrderParams {
                            intent: INTENT_SELL_LONG,
                            price: 200_000 + (i as u64) * 1_000,
                            qty: 5,
                            ioc: false,
                            post_only: true,
                        },
                    ),
                ],
                Some(&m.kp.pubkey()),
                &[&m.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
    }
    h.svm.expire_blockhash();
    let res_sec = h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas_sec,
                &taker_sec,
                PlaceOrderParams {
                    intent: INTENT_BUY_LONG,
                    price: 300_000,
                    qty: 40,
                    ioc: true,
                    post_only: false,
                },
            )],
            Some(&taker_sec.kp.pubkey()),
            &[&taker_sec.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();

    // Benchmark 2: 8-fill Atomic Mint-Match sweep (`BuyLong` sweeping 8 resting `BuyShort`s)
    let ts2 = start_ts + 10_000;
    h.set_time(ts2);
    h.set_custody(custody, 1_000_000_000, ts2);
    let pdas_mint = h.init_market_and_book(custody, ts2, 3600, 100_000_000, 150, 1);
    let taker_mint = h.create_actor(&pdas_mint, 500_000_000);
    for i in 0..MAX_FILLS_PER_TX {
        let m = h.create_actor(&pdas_mint, 50_000_000);
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ClobHarness::place_order_ix(
                    &pdas_mint,
                    &m,
                    PlaceOrderParams {
                        intent: INTENT_BUY_SHORT,
                        price: 1_250_000 - (i as u64) * 1_000,
                        qty: 5,
                        ioc: false,
                        post_only: true,
                    },
                )],
                Some(&m.kp.pubkey()),
                &[&m.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
    }
    h.svm.expire_blockhash();
    let res_mint = h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas_mint,
                &taker_mint,
                PlaceOrderParams {
                    intent: INTENT_BUY_LONG,
                    price: 300_000,
                    qty: 40,
                    ioc: true,
                    post_only: false,
                },
            )],
            Some(&taker_mint.kp.pubkey()),
            &[&taker_mint.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();

    // Benchmark 3: 8-fill Atomic Merge-Match sweep (`SellLong` sweeping 8 resting `SellShort`s)
    let ts3 = start_ts + 20_000;
    h.set_time(ts3);
    h.set_custody(custody, 1_000_000_000, ts3);
    let pdas_merge = h.init_market_and_book(custody, ts3, 3600, 100_000_000, 150, 1);
    let taker_merge = h.create_actor(&pdas_merge, 500_000_000);
    h.svm.expire_blockhash();
    h.svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::mint_cs_ix(&pdas_merge, &taker_merge, 40)],
            Some(&taker_merge.kp.pubkey()),
            &[&taker_merge.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();
    for i in 0..MAX_FILLS_PER_TX {
        let m = h.create_actor(&pdas_merge, 50_000_000);
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[
                    ClobHarness::mint_cs_ix(&pdas_merge, &m, 5),
                    ClobHarness::place_order_ix(
                        &pdas_merge,
                        &m,
                        PlaceOrderParams {
                            intent: INTENT_SELL_SHORT,
                            price: 1_200_000 + (i as u64) * 1_000,
                            qty: 5,
                            ioc: false,
                            post_only: true,
                        },
                    ),
                ],
                Some(&m.kp.pubkey()),
                &[&m.kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
    }
    h.svm.expire_blockhash();
    let res_merge = h
        .svm
        .send_transaction(Transaction::new_signed_with_payer(
            &[ClobHarness::place_order_ix(
                &pdas_merge,
                &taker_merge,
                PlaceOrderParams {
                    intent: INTENT_SELL_LONG,
                    price: 200_000,
                    qty: 40,
                    ioc: true,
                    post_only: false,
                },
            )],
            Some(&taker_merge.kp.pubkey()),
            &[&taker_merge.kp],
            h.svm.latest_blockhash(),
        ))
        .unwrap();

    let b_sec = h.load_book(&pdas_sec.order_book);
    let b_mint = h.load_book(&pdas_mint.order_book);
    let b_merge = h.load_book(&pdas_merge.order_book);

    assert_eq!(b_sec.total_fills, 8);
    assert_eq!(b_sec.secondary_fills, 8);
    assert_eq!(b_sec.orders.iter().filter(|o| o.active == 1).count(), 0);
    assert_eq!(b_sec.ledger.iter().filter(|l| l.active == 1).count(), 8);

    assert_eq!(b_mint.total_fills, 8);
    assert_eq!(b_mint.mint_match_fills, 8);
    assert_eq!(b_mint.orders.iter().filter(|o| o.active == 1).count(), 0);
    assert_eq!(b_mint.ledger.iter().filter(|l| l.active == 1).count(), 8);

    assert_eq!(b_merge.total_fills, 8);
    assert_eq!(b_merge.merge_match_fills, 8);
    assert_eq!(b_merge.orders.iter().filter(|o| o.active == 1).count(), 0);
    assert_eq!(b_merge.ledger.iter().filter(|l| l.active == 1).count(), 8);

    println!(
        "\n=== VISE CLOB 8-FILL COMPUTE UNIT BENCHMARK (MAX_FILLS_PER_TX = 8) ===\n\
         - 8-Fill Secondary Sweep:          {} CU (fills={}, distinct_makers_credited={}, remaining_orders=0)\n\
         - 8-Fill Atomic Mint-Match Sweep:  {} CU (fills={}, distinct_makers_credited={}, remaining_orders=0)\n\
         - 8-Fill Atomic Merge-Match Sweep: {} CU (fills={}, distinct_makers_credited={}, remaining_orders=0)\n\
         (CPIs batched outside matching loop via ExecutionPlan; Default Solana tx CU limit = 200,000 CU)\n",
        res_sec.compute_units_consumed,
        b_sec.secondary_fills,
        b_sec.ledger.iter().filter(|l| l.active == 1).count(),
        res_mint.compute_units_consumed,
        b_mint.mint_match_fills,
        b_mint.ledger.iter().filter(|l| l.active == 1).count(),
        res_merge.compute_units_consumed,
        b_merge.merge_match_fills,
        b_merge.ledger.iter().filter(|l| l.active == 1).count(),
    );

    assert!(res_sec.compute_units_consumed < 200_000);
    assert!(res_mint.compute_units_consumed < 200_000);
    assert!(res_merge.compute_units_consumed < 200_000);
    h.assert_all_five_invariants(&pdas_sec, "bench_sec");
    h.assert_all_five_invariants(&pdas_mint, "bench_mint");
    h.assert_all_five_invariants(&pdas_merge, "bench_merge");
}

struct SplitMix64(u64);
impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: u64, hi_inclusive: u64) -> u64 {
        lo + (self.next_u64() % (hi_inclusive - lo + 1))
    }
}

#[test]
fn property_fuzz_1000_randomized_multi_actor_sequences_verify_all_five_invariants() {
    let base_ts = 1_900_000_000i64;
    let mut h = ClobHarness::new(base_ts);
    let custody = sol_custody_pubkey();

    // Pre-create 5 persistent actor wallets with huge SOL + USDC balances so each sequence only attaches
    // fresh strip token accounts and runs real on-chain SBF instructions!
    let mut base_wallets: Vec<(Keypair, Pubkey)> = Vec::new();
    for _ in 0..5 {
        let kp = Keypair::new();
        h.svm.airdrop(&kp.pubkey(), 100_000_000_000).unwrap();
        let usdc_kp = Keypair::new();
        let rent = h
            .svm
            .minimum_balance_for_rent_exemption(SplTokenAccountState::LEN);
        let initial_usdc = 500_000_000_000u64; // $500,000 USDC per actor
        h.svm.expire_blockhash();
        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[
                    system_instruction::create_account(
                        &h.payer.pubkey(),
                        &usdc_kp.pubkey(),
                        rent,
                        SplTokenAccountState::LEN as u64,
                        &spl_token::ID,
                    ),
                    spl_token::instruction::initialize_account(
                        &spl_token::ID,
                        &usdc_kp.pubkey(),
                        &h.usdc_mint,
                        &kp.pubkey(),
                    )
                    .unwrap(),
                    spl_token::instruction::mint_to(
                        &spl_token::ID,
                        &h.usdc_mint,
                        &usdc_kp.pubkey(),
                        &h.payer.pubkey(),
                        &[],
                        initial_usdc,
                    )
                    .unwrap(),
                ],
                Some(&h.payer.pubkey()),
                &[&h.payer, &usdc_kp],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        base_wallets.push((kp, usdc_kp.pubkey()));
    }

    let mut rng = SplitMix64(0x5649_5345_2026_1205);
    let num_sequences = 1_000usize;
    let mut total_secondary = 0u64;
    let mut total_mint_matches = 0u64;
    let mut total_merge_matches = 0u64;

    for seq in 0..num_sequences {
        let start_ts = base_ts + (seq as i64) * 10_000;
        h.set_time(start_ts);
        let open_rate = 1_000_000_000u128 + (seq as u128) * 1_000_000;
        h.set_custody(custody, open_rate, start_ts);

        // Randomize valid R_max config across sequences: ($10, $50, $100 notional) x (50, 100, 150, 200 bps)
        let notionals = [10_000_000u64, 50_000_000, 100_000_000];
        let caps = [50u64, 100, 150, 200];
        let notional = notionals[(rng.next_u64() as usize) % notionals.len()];
        let cap_bps = caps[(rng.next_u64() as usize) % caps.len()];
        let r_max = (notional * cap_bps) / 10_000;

        let pdas = h.init_market_and_book(custody, start_ts, 3600, notional, cap_bps, 1);

        let mut actors: Vec<Actor> = Vec::with_capacity(5);
        for (kp, usdc) in base_wallets.iter() {
            let (long, short) =
                h.attach_strip_accounts_for_existing_actor(&kp.pubkey(), *usdc, &pdas);
            actors.push(Actor {
                kp: kp.insecure_clone(),
                usdc: *usdc,
                long,
                short,
            });
        }

        let usdc_sum_before: u64 = actors.iter().map(|a| h.spl_bal(&a.usdc)).sum();

        // Execute 12 randomized operations across the 5 actors, checking all 5 invariants after EVERY step!
        for step in 0..12 {
            let a_idx = (rng.next_u64() as usize) % actors.len();
            let op = rng.range(0, 9);
            h.svm.expire_blockhash();

            match op {
                // Direct MintCompleteSet
                0 => {
                    let qty = rng.range(1, 8);
                    let _ = h.svm.send_transaction(Transaction::new_signed_with_payer(
                        &[ClobHarness::mint_cs_ix(&pdas, &actors[a_idx], qty)],
                        Some(&actors[a_idx].kp.pubkey()),
                        &[&actors[a_idx].kp],
                        h.svm.latest_blockhash(),
                    ));
                }
                // Direct RedeemCompleteSet (if actor holds both legs)
                1 => {
                    let max_r = h.t22_bal(&actors[a_idx].long).min(h.t22_bal(&actors[a_idx].short));
                    if max_r > 0 {
                        let qty = rng.range(1, max_r);
                        let _ = h.svm.send_transaction(Transaction::new_signed_with_payer(
                            &[ClobHarness::redeem_cs_ix(&pdas, &actors[a_idx], qty)],
                            Some(&actors[a_idx].kp.pubkey()),
                            &[&actors[a_idx].kp],
                            h.svm.latest_blockhash(),
                        ));
                    }
                }
                // Cancel a random active resting order
                2 => {
                    let b = h.load_book(&pdas.order_book);
                    if let Some(slot) = b.orders.iter().find(|s| s.active == 1) {
                        if let Some(owner_actor) =
                            actors.iter().find(|x| x.kp.pubkey() == slot.owner)
                        {
                            let _ = h.svm.send_transaction(Transaction::new_signed_with_payer(
                                &[ClobHarness::cancel_ix(&pdas, owner_actor, slot.order_id)],
                                Some(&owner_actor.kp.pubkey()),
                                &[&owner_actor.kp],
                                h.svm.latest_blockhash(),
                            ));
                        }
                    }
                }
                // Claim proceeds (either owner-signed `claim_proceeds` or permissionless `claim_for`)
                3 => {
                    let b = h.load_book(&pdas.order_book);
                    if let Some(le) = b.ledger.iter().find(|e| e.active == 1) {
                        if let Some(owner_actor) =
                            actors.iter().find(|x| x.kp.pubkey() == le.owner)
                        {
                            if rng.next_u64() & 1 == 0 {
                                let _ =
                                    h.svm.send_transaction(Transaction::new_signed_with_payer(
                                        &[ClobHarness::claim_ix(&pdas, owner_actor)],
                                        Some(&owner_actor.kp.pubkey()),
                                        &[&owner_actor.kp],
                                        h.svm.latest_blockhash(),
                                    ));
                            } else {
                                let _ =
                                    h.svm.send_transaction(Transaction::new_signed_with_payer(
                                        &[ClobHarness::claim_for_ix(
                                            &pdas,
                                            &h.payer.pubkey(),
                                            owner_actor,
                                        )],
                                        Some(&h.payer.pubkey()),
                                        &[&h.payer],
                                        h.svm.latest_blockhash(),
                                    ));
                            }
                        }
                    }
                }
                // Place randomized CLOB order across all 4 intents, IOC/Limit/PostOnly, and boundary/mid prices!
                _ => {
                    let intent = (rng.next_u64() % 4) as u8;
                    let price = match rng.range(0, 5) {
                        0 => 1,
                        1 => r_max - 1,
                        _ => {
                            // Cluster prices near 10%..90% of r_max so Mint/Merge/Secondary matches cross frequently!
                            let band_lo = (r_max / 5).max(1);
                            let band_hi = ((r_max * 4) / 5).max(band_lo);
                            rng.range(band_lo, band_hi)
                        }
                    };
                    let qty = rng.range(1, 10);
                    let mode = rng.range(0, 4);
                    let (ioc, post_only) = match mode {
                        0 => (true, false),
                        1 => (false, true),
                        _ => (false, false),
                    };
                    let _ = h.svm.send_transaction(Transaction::new_signed_with_payer(
                        &[ClobHarness::place_order_ix(
                            &pdas,
                            &actors[a_idx],
                            PlaceOrderParams {
                                intent,
                                price,
                                qty,
                                ioc,
                                post_only,
                            },
                        )],
                        Some(&actors[a_idx].kp.pubkey()),
                        &[&actors[a_idx].kp],
                        h.svm.latest_blockhash(),
                    ));
                }
            }

            h.assert_all_five_invariants(&pdas, &format!("seq={seq}_step={step}"));
        }

        let b_pre_settle = h.load_book(&pdas.order_book);
        total_secondary += b_pre_settle.secondary_fills;
        total_mint_matches += b_pre_settle.mint_match_fills;
        total_merge_matches += b_pre_settle.merge_match_fills;

        // Settle at randomized rate outcome (zero accrual, boundary 1 uUSDC, normal mid-range, exact cap, cap-breaching spike, or late drift)
        let end_ts = start_ts + 3600;
        let (delta_rate, cust_ts, settle_ts) = match seq % 5 {
            0 => (0u128, end_ts, end_ts),                                 // zero accrual -> Long=0
            1 => (1u128, end_ts, end_ts),                                 // minimal non-zero ceiling
            2 => (((r_max as u128) * 1_000_000_000) / (notional as u128) / 2, end_ts - 7, end_ts), // forward extrapolation
            3 => (((r_max as u128) * 1_000_000_000) / (notional as u128) * 3, end_ts, end_ts),     // cap-breaching -> Short=0
            _ => (((r_max as u128) * 1_000_000_000) / (notional as u128) / 3, end_ts + 45, end_ts + 45), // late drift
        };
        h.set_custody(custody, open_rate + delta_rate, cust_ts);
        h.set_time(settle_ts);

        h.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[Instruction {
                    program_id: vise::ID,
                    accounts: vise::accounts::Settle {
                        settler: h.payer.pubkey(),
                        market: pdas.market,
                        custody,
                        creator: h.payer.pubkey(),
                    }
                    .to_account_metas(None),
                    data: vise::instruction::Settle {}.data(),
                }],
                Some(&h.payer.pubkey()),
                &[&h.payer],
                h.svm.latest_blockhash(),
            ))
            .unwrap();
        h.assert_all_five_invariants(&pdas, &format!("seq={seq}_settled"));

        // Post-settlement unwind: cancel all resting orders, `claim_for` all ledgers, redeem all Long & Short
        let b_settled = h.load_book(&pdas.order_book);
        for slot in b_settled.orders.iter() {
            if slot.active == 1 {
                let owner_actor = actors.iter().find(|x| x.kp.pubkey() == slot.owner).unwrap();
                h.svm.expire_blockhash();
                h.svm
                    .send_transaction(Transaction::new_signed_with_payer(
                        &[ClobHarness::cancel_ix(&pdas, owner_actor, slot.order_id)],
                        Some(&owner_actor.kp.pubkey()),
                        &[&owner_actor.kp],
                        h.svm.latest_blockhash(),
                    ))
                    .unwrap();
            }
        }
        let b_after_cancel = h.load_book(&pdas.order_book);
        for le in b_after_cancel.ledger.iter() {
            if le.active == 1 {
                let owner_actor = actors.iter().find(|x| x.kp.pubkey() == le.owner).unwrap();
                h.svm.expire_blockhash();
                h.svm
                    .send_transaction(Transaction::new_signed_with_payer(
                        &[ClobHarness::claim_for_ix(
                            &pdas,
                            &h.payer.pubkey(),
                            owner_actor,
                        )],
                        Some(&h.payer.pubkey()),
                        &[&h.payer],
                        h.svm.latest_blockhash(),
                    ))
                    .unwrap();
            }
        }
        for actor in actors.iter() {
            let l_bal = h.t22_bal(&actor.long);
            let s_bal = h.t22_bal(&actor.short);
            let mut ixs = Vec::new();
            if l_bal > 0 {
                ixs.push(Instruction {
                    program_id: vise::ID,
                    accounts: vise::accounts::RedeemLong {
                        user: actor.kp.pubkey(),
                        market: pdas.market,
                        settlement_vault: pdas.settlement_vault,
                        long_mint: pdas.long_mint,
                        user_usdc: actor.usdc,
                        user_long: actor.long,
                        token_program: spl_token::ID,
                        token_2022_program: spl_token_2022::ID,
                    }
                    .to_account_metas(None),
                    data: vise::instruction::RedeemLong { qty: l_bal }.data(),
                });
            }
            if s_bal > 0 {
                ixs.push(Instruction {
                    program_id: vise::ID,
                    accounts: vise::accounts::RedeemShort {
                        user: actor.kp.pubkey(),
                        market: pdas.market,
                        settlement_vault: pdas.settlement_vault,
                        short_mint: pdas.short_mint,
                        user_usdc: actor.usdc,
                        user_short: actor.short,
                        token_program: spl_token::ID,
                        token_2022_program: spl_token_2022::ID,
                    }
                    .to_account_metas(None),
                    data: vise::instruction::RedeemShort { qty: s_bal }.data(),
                });
            }
            if !ixs.is_empty() {
                h.svm.expire_blockhash();
                h.svm
                    .send_transaction(Transaction::new_signed_with_payer(
                        &ixs,
                        Some(&actor.kp.pubkey()),
                        &[&actor.kp],
                        h.svm.latest_blockhash(),
                    ))
                    .unwrap();
            }
        }

        // Exact zero vault drain AND global zero-sum actor USDC conservation across the entire sequence!
        assert_eq!(h.spl_bal(&pdas.settlement_vault), 0, "seq {seq} settlement_vault != 0");
        assert_eq!(h.spl_bal(&pdas.usdc_escrow_vault), 0, "seq {seq} usdc_escrow != 0");
        assert_eq!(h.t22_bal(&pdas.long_escrow_vault), 0, "seq {seq} long_escrow != 0");
        assert_eq!(h.t22_bal(&pdas.short_escrow_vault), 0, "seq {seq} short_escrow != 0");
        assert_eq!(h.t22_supply(&pdas.long_mint), 0, "seq {seq} long supply != 0");
        assert_eq!(h.t22_supply(&pdas.short_mint), 0, "seq {seq} short supply != 0");

        let usdc_sum_after: u64 = actors.iter().map(|a| h.spl_bal(&a.usdc)).sum();
        assert_eq!(
            usdc_sum_after, usdc_sum_before,
            "seq {seq} leaked or created micro-USDC across actors!"
        );
    }

    println!(
        "\n=== PROPERTY FUZZ SUMMARY ({num_sequences} FULL ON-CHAIN SEQUENCES) ===\n\
         - Secondary fills executed:   {total_secondary}\n\
         - Atomic Mint-Matches:        {total_mint_matches}\n\
         - Atomic Merge-Matches:       {total_merge_matches}\n\
         - All 5 invariants + 0-micro-USDC actor conservation verified across 100% of steps!\n"
    );
    assert!(total_secondary > 0 && total_mint_matches > 0 && total_merge_matches > 0);
}
