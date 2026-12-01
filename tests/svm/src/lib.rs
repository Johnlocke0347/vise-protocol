#![allow(deprecated)]

#[cfg(test)]
mod clob_tests;

#[cfg(test)]
mod gate2_lifecycle_tests {
    use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
    use litesvm::LiteSVM;
    use solana_sdk::{
        account::Account as SdkAccount,
        clock::Clock,
        instruction::Instruction,
        program_option::COption,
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
            encode_u128_le, ADAPTER_DEVNET_MIRROR, ADAPTER_JUPITER_MAINNET,
            JUPITER_PERPETUALS_PROGRAM_ID, OFFSET_CUMULATIVE_INTEREST_RATE, OFFSET_LAST_UPDATE,
        },
        state::{RateMarket, MARKET_STATUS_ACTIVE, MARKET_STATUS_SETTLED},
        InitializeMarketParams,
    };

    const VISE_SO: &[u8] = include_bytes!("../../../target/deploy/vise.so");
    const MIRROR_SO: &[u8] = include_bytes!("../../../target/deploy/vise_custody_mirror.so");
    const SOL_MAINNET_BYTES: &[u8] =
        include_bytes!("../../../data/fixtures/sol_custody_mainnet.bin");
    const USDC_MAINNET_BYTES: &[u8] =
        include_bytes!("../../../data/fixtures/usdc_custody_mainnet.bin");

    fn sol_custody_pubkey() -> Pubkey {
        "7xS2gz2bTp3fwCC7knJvUWTEU9Tycczu6VhJYKgi1wdz"
            .parse()
            .unwrap()
    }

    struct TestEnv {
        svm: LiteSVM,
        payer: Keypair,
        usdc_mint: Pubkey,
    }

    impl TestEnv {
        fn new(initial_unix_ts: i64) -> Self {
            let mut svm = LiteSVM::new();
            svm.add_program(vise::ID, VISE_SO).unwrap();
            svm.add_program(vise_custody_mirror::ID, MIRROR_SO).unwrap();

            let mut clock = svm.get_sysvar::<Clock>();
            clock.unix_timestamp = initial_unix_ts;
            svm.set_sysvar::<Clock>(&clock);

            let payer = Keypair::new();
            svm.airdrop(&payer.pubkey(), 50_000_000_000).unwrap();

            // Create 6-decimal SPL Token USDC mint
            let usdc_mint_kp = Keypair::new();
            let mint_rent = svm.minimum_balance_for_rent_exemption(SplMintState::LEN);
            let create_mint_ix = system_instruction::create_account(
                &payer.pubkey(),
                &usdc_mint_kp.pubkey(),
                mint_rent,
                SplMintState::LEN as u64,
                &spl_token::ID,
            );
            let init_mint_ix = spl_token::instruction::initialize_mint(
                &spl_token::ID,
                &usdc_mint_kp.pubkey(),
                &payer.pubkey(),
                None,
                6,
            )
            .unwrap();
            let tx = Transaction::new_signed_with_payer(
                &[create_mint_ix, init_mint_ix],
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

        fn set_time(&mut self, unix_ts: i64) {
            let mut clock = self.svm.get_sysvar::<Clock>();
            clock.unix_timestamp = unix_ts;
            clock.slot += 10;
            self.svm.set_sysvar::<Clock>(&clock);
            self.svm.expire_blockhash();
        }

        fn set_mainnet_custody(&mut self, pubkey: Pubkey, bytes: &[u8]) {
            self.svm
                .set_account(
                    pubkey,
                    SdkAccount {
                        lamports: 15_000_000,
                        data: bytes.to_vec(),
                        owner: JUPITER_PERPETUALS_PROGRAM_ID,
                        executable: false,
                        rent_epoch: 0,
                    },
                )
                .unwrap();
        }

        fn create_spl_usdc_account(&mut self, owner: &Pubkey, initial_amount: u64) -> Pubkey {
            let acc = Keypair::new();
            let rent = self
                .svm
                .minimum_balance_for_rent_exemption(SplTokenAccountState::LEN);
            let mut ixs = vec![
                system_instruction::create_account(
                    &self.payer.pubkey(),
                    &acc.pubkey(),
                    rent,
                    SplTokenAccountState::LEN as u64,
                    &spl_token::ID,
                ),
                spl_token::instruction::initialize_account(
                    &spl_token::ID,
                    &acc.pubkey(),
                    &self.usdc_mint,
                    owner,
                )
                .unwrap(),
            ];
            if initial_amount > 0 {
                ixs.push(
                    spl_token::instruction::mint_to(
                        &spl_token::ID,
                        &self.usdc_mint,
                        &acc.pubkey(),
                        &self.payer.pubkey(),
                        &[],
                        initial_amount,
                    )
                    .unwrap(),
                );
            }
            let tx = Transaction::new_signed_with_payer(
                &ixs,
                Some(&self.payer.pubkey()),
                &[&self.payer, &acc],
                self.svm.latest_blockhash(),
            );
            self.svm.send_transaction(tx).unwrap();
            acc.pubkey()
        }

        fn create_token2022_account(&mut self, mint: &Pubkey, owner: &Pubkey) -> Pubkey {
            let acc = Keypair::new();
            let rent = self
                .svm
                .minimum_balance_for_rent_exemption(Token2022AccountState::LEN);
            let ixs = vec![
                system_instruction::create_account(
                    &self.payer.pubkey(),
                    &acc.pubkey(),
                    rent,
                    Token2022AccountState::LEN as u64,
                    &spl_token_2022::ID,
                ),
                spl_token_2022::instruction::initialize_account3(
                    &spl_token_2022::ID,
                    &acc.pubkey(),
                    mint,
                    owner,
                )
                .unwrap(),
            ];
            let tx = Transaction::new_signed_with_payer(
                &ixs,
                Some(&self.payer.pubkey()),
                &[&self.payer, &acc],
                self.svm.latest_blockhash(),
            );
            self.svm.send_transaction(tx).unwrap();
            acc.pubkey()
        }

        fn spl_balance(&self, account: &Pubkey) -> u64 {
            let acc = self.svm.get_account(account).unwrap();
            SplTokenAccountState::unpack(&acc.data).unwrap().amount
        }

        fn token2022_balance(&self, account: &Pubkey) -> u64 {
            let acc = self.svm.get_account(account).unwrap();
            Token2022AccountState::unpack(&acc.data).unwrap().amount
        }

        fn token2022_mint(&self, mint: &Pubkey) -> Token2022MintState {
            let acc = self.svm.get_account(mint).unwrap();
            assert_eq!(acc.owner, spl_token_2022::ID);
            Token2022MintState::unpack(&acc.data).unwrap()
        }

        fn load_market(&self, market: &Pubkey) -> RateMarket {
            let acc = self.svm.get_account(market).unwrap();
            let mut slice: &[u8] = &acc.data;
            RateMarket::try_deserialize(&mut slice).unwrap()
        }
    }

    struct MarketPdas {
        market: Pubkey,
        settlement_vault: Pubkey,
        long_mint: Pubkey,
        short_mint: Pubkey,
    }

    fn derive_market_pdas(custody: &Pubkey, epoch_start_seed: i64) -> MarketPdas {
        let (market, _) = Pubkey::find_program_address(
            &[b"market", custody.as_ref(), &epoch_start_seed.to_le_bytes()],
            &vise::ID,
        );
        let (settlement_vault, _) =
            Pubkey::find_program_address(&[b"settlement_vault", market.as_ref()], &vise::ID);
        let (long_mint, _) =
            Pubkey::find_program_address(&[b"long_mint", market.as_ref()], &vise::ID);
        let (short_mint, _) =
            Pubkey::find_program_address(&[b"short_mint", market.as_ref()], &vise::ID);
        MarketPdas {
            market,
            settlement_vault,
            long_mint,
            short_mint,
        }
    }

    #[test]
    fn full_lifecycle_on_cloned_real_mainnet_sol_custody_drains_vault_to_zero() {
        // Real SOL Custody fixture has last_update = 1_796_135_311, cum_rate = 1_088_424_140
        let start_ts = 1_796_135_315i64;
        let duration = 7 * 86_400i64; // 7-day market
        let mut env = TestEnv::new(start_ts);
        let custody = sol_custody_pubkey();
        env.set_mainnet_custody(custody, SOL_MAINNET_BYTES);

        let pdas = derive_market_pdas(&custody, start_ts);
        let bounty = 50_000_000u64; // 0.05 SOL

        let init_ix = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::InitializeMarket {
                creator: env.payer.pubkey(),
                custody,
                market: pdas.market,
                usdc_mint: env.usdc_mint,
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
                    epoch_start_seed: start_ts,
                    epoch_duration_secs: duration,
                    notional_per_contract: 100_000_000, // $100
                    cap_bps: 150,                       // 150 bps -> R_max = $1.50 = 1_500_000 uUSDC
                    min_order_qty: 1,
                    max_drift_secs: 180,
                    keeper_bounty_lamports: bounty,
                    adapter_version: ADAPTER_JUPITER_MAINNET,
                },
            }
            .data(),
        };

        let tx = Transaction::new_signed_with_payer(
            &[init_ix],
            Some(&env.payer.pubkey()),
            &[&env.payer],
            env.svm.latest_blockhash(),
        );
        env.svm.send_transaction(tx).unwrap();

        // Verify Token-2022 mints (zero decimals, sole mint authority = market PDA, no freeze authority)
        let long_mint_state = env.token2022_mint(&pdas.long_mint);
        let short_mint_state = env.token2022_mint(&pdas.short_mint);
        assert_eq!(long_mint_state.decimals, 0);
        assert_eq!(short_mint_state.decimals, 0);
        assert_eq!(long_mint_state.mint_authority, COption::Some(pdas.market));
        assert_eq!(short_mint_state.mint_authority, COption::Some(pdas.market));
        assert_eq!(long_mint_state.freeze_authority, COption::None);
        assert_eq!(short_mint_state.freeze_authority, COption::None);

        let m0 = env.load_market(&pdas.market);
        assert_eq!(m0.status, MARKET_STATUS_ACTIVE);
        assert_eq!(m0.r_max, 1_500_000);
        // Opening rate extrapolated 4s forward from 1_796_135_311 -> 1_088_424_140 + ceil(14931*4/3600) = 1_088_424_157
        assert_eq!(m0.opening_rate(), 1_088_424_157);

        // Trader A mints 100 complete sets ($150 USDC), redeems 40 complete sets ($60 USDC), leaving 60 sets
        let trader = Keypair::new();
        env.svm.airdrop(&trader.pubkey(), 2_000_000_000).unwrap();
        let trader_usdc = env.create_spl_usdc_account(&trader.pubkey(), 200_000_000);
        let trader_long = env.create_token2022_account(&pdas.long_mint, &trader.pubkey());
        let trader_short = env.create_token2022_account(&pdas.short_mint, &trader.pubkey());

        let mint_ix = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::MintCompleteSet {
                user: trader.pubkey(),
                market: pdas.market,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                user_usdc: trader_usdc,
                user_long: trader_long,
                user_short: trader_short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::MintCompleteSet { qty: 100 }.data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[mint_ix],
                Some(&trader.pubkey()),
                &[&trader],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        assert_eq!(env.spl_balance(&pdas.settlement_vault), 150_000_000);
        assert_eq!(env.token2022_mint(&pdas.long_mint).supply, 100);
        assert_eq!(env.token2022_mint(&pdas.short_mint).supply, 100);

        let redeem_cs_ix = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::RedeemCompleteSet {
                user: trader.pubkey(),
                market: pdas.market,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                short_mint: pdas.short_mint,
                user_usdc: trader_usdc,
                user_long: trader_long,
                user_short: trader_short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::RedeemCompleteSet { qty: 40 }.data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[redeem_cs_ix],
                Some(&trader.pubkey()),
                &[&trader],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        assert_eq!(env.spl_balance(&pdas.settlement_vault), 90_000_000);
        assert_eq!(env.token2022_mint(&pdas.long_mint).supply, 60);
        assert_eq!(env.token2022_mint(&pdas.short_mint).supply, 60);

        // Early settle before epoch_end must fail
        let keeper = Keypair::new();
        env.svm.airdrop(&keeper.pubkey(), 1_000_000_000).unwrap();
        let settle_ix = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::Settle {
                settler: keeper.pubkey(),
                market: pdas.market,
                custody,
                creator: env.payer.pubkey(),
            }
            .to_account_metas(None),
            data: vise::instruction::Settle {}.data(),
        };
        assert!(env
            .svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[settle_ix.clone()],
                Some(&keeper.pubkey()),
                &[&keeper],
                env.svm.latest_blockhash(),
            ))
            .is_err());

        // Advance Custody state to 5s before epoch_end with +10_000_000 rate accrual (~1.00%),
        // then settle right at epoch_end (extrapolates remaining 5s -> drift_secs == 0, 100% bounty to keeper)
        let epoch_end = start_ts + duration;
        let mut updated_custody = SOL_MAINNET_BYTES.to_vec();
        let pre_end_ts = epoch_end - 5;
        let pre_end_rate = m0.opening_rate() + 9_999_979; // +21 extrapolated over 5s => exact +10_000_000 ($1.00)
        updated_custody[OFFSET_CUMULATIVE_INTEREST_RATE..OFFSET_CUMULATIVE_INTEREST_RATE + 16]
            .copy_from_slice(&encode_u128_le(pre_end_rate));
        updated_custody[OFFSET_LAST_UPDATE..OFFSET_LAST_UPDATE + 8]
            .copy_from_slice(&pre_end_ts.to_le_bytes());
        env.set_mainnet_custody(custody, &updated_custody);
        env.set_time(epoch_end);

        let keeper_bal_before = env.svm.get_account(&keeper.pubkey()).unwrap().lamports;
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[settle_ix.clone()],
                Some(&keeper.pubkey()),
                &[&keeper],
                env.svm.latest_blockhash(),
            ))
            .unwrap();
        let keeper_bal_after = env.svm.get_account(&keeper.pubkey()).unwrap().lamports;
        // Keeper received 50_000_000 lamports minus 5_000 lamport tx fee
        assert_eq!(keeper_bal_after - keeper_bal_before, bounty - 5_000);

        let m_settled = env.load_market(&pdas.market);
        assert_eq!(m_settled.status, MARKET_STATUS_SETTLED);
        assert_eq!(m_settled.settlement_drift_secs, 0);
        assert_eq!(m_settled.late_settled, 0);
        assert_eq!(m_settled.payout_long + m_settled.payout_short, m_settled.r_max);
        assert_eq!(m_settled.payout_long, 1_000_000); // ceil((9_999_979 + 21)*1e8/1e9) = $1.00 exact
        assert_eq!(m_settled.payout_short, 500_000);

        // Duplicate settle rejected
        env.svm.expire_blockhash();
        assert!(env
            .svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[settle_ix],
                Some(&keeper.pubkey()),
                &[&keeper],
                env.svm.latest_blockhash(),
            ))
            .is_err());

        // Post-settlement invariant before redemption
        assert_eq!(
            env.spl_balance(&pdas.settlement_vault),
            60 * m_settled.payout_long + 60 * m_settled.payout_short
        );

        // Redeem all 60 Rate Long and 60 Rate Short -> vault drains to EXACT 0
        let redeem_l = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::RedeemLong {
                user: trader.pubkey(),
                market: pdas.market,
                settlement_vault: pdas.settlement_vault,
                long_mint: pdas.long_mint,
                user_usdc: trader_usdc,
                user_long: trader_long,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::RedeemLong { qty: 60 }.data(),
        };
        let redeem_s = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::RedeemShort {
                user: trader.pubkey(),
                market: pdas.market,
                settlement_vault: pdas.settlement_vault,
                short_mint: pdas.short_mint,
                user_usdc: trader_usdc,
                user_short: trader_short,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::RedeemShort { qty: 60 }.data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[redeem_l, redeem_s],
                Some(&trader.pubkey()),
                &[&trader],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        assert_eq!(env.spl_balance(&pdas.settlement_vault), 0);
        assert_eq!(env.spl_balance(&trader_usdc), 200_000_000);
        assert_eq!(env.token2022_mint(&pdas.long_mint).supply, 0);
        assert_eq!(env.token2022_mint(&pdas.short_mint).supply, 0);
        assert_eq!(env.token2022_balance(&trader_long), 0);
        assert_eq!(env.token2022_balance(&trader_short), 0);
    }

    #[test]
    fn zero_sum_and_zero_payout_burn_across_zero_normal_cap_and_boundary_regimes() {
        // Test cases: (label, delta_cum_rate_on_100_notional, expected_long, expected_short)
        // With notional = 100_000_000 ($100) and cap_bps = 150 -> r_max = 1_500_000 ($1.50):
        //   cost = ceil(delta_rate * 100_000_000 / 1_000_000_000) = ceil(delta_rate / 10)
        let cases: &[(&str, u128, u64, u64)] = &[
            ("zero_accrual", 0, 0, 1_500_000),
            ("lower_boundary_1_uusdc", 1, 1, 1_499_999),
            ("normal_worked_example", 10_000_000, 1_000_000, 500_000),
            ("upper_boundary_rmax_minus_1", 14_999_990, 1_499_999, 1),
            ("exact_cap_hit", 15_000_000, 1_500_000, 0),
            ("cap_breaching_spike", 95_000_000, 1_500_000, 0),
        ];

        let custody = sol_custody_pubkey();

        for (idx, (label, delta_rate, exp_long, exp_short)) in cases.iter().enumerate() {
            let start_ts = 1_800_000_000i64 + (idx as i64) * 10_000;
            let duration = 3600i64;
            let mut env = TestEnv::new(start_ts);

            // Set Custody last_update == start_ts so opening_rate is exact
            let mut c_bytes = SOL_MAINNET_BYTES.to_vec();
            let base_rate = 2_000_000_000u128;
            c_bytes[OFFSET_CUMULATIVE_INTEREST_RATE..OFFSET_CUMULATIVE_INTEREST_RATE + 16]
                .copy_from_slice(&encode_u128_le(base_rate));
            c_bytes[OFFSET_LAST_UPDATE..OFFSET_LAST_UPDATE + 8]
                .copy_from_slice(&start_ts.to_le_bytes());
            env.set_mainnet_custody(custody, &c_bytes);

            let pdas = derive_market_pdas(&custody, start_ts);
            let init_ix = Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::InitializeMarket {
                    creator: env.payer.pubkey(),
                    custody,
                    market: pdas.market,
                    usdc_mint: env.usdc_mint,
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
                        epoch_start_seed: start_ts,
                        epoch_duration_secs: duration,
                        notional_per_contract: 100_000_000,
                        cap_bps: 150,
                        min_order_qty: 1,
                        max_drift_secs: 180,
                        keeper_bounty_lamports: 0,
                        adapter_version: ADAPTER_JUPITER_MAINNET,
                    },
                }
                .data(),
            };
            env.svm
                .send_transaction(Transaction::new_signed_with_payer(
                    &[init_ix],
                    Some(&env.payer.pubkey()),
                    &[&env.payer],
                    env.svm.latest_blockhash(),
                ))
                .unwrap();

            let user_usdc = env.create_spl_usdc_account(&env.payer.pubkey(), 50_000_000);
            let user_long = env.create_token2022_account(&pdas.long_mint, &env.payer.pubkey());
            let user_short = env.create_token2022_account(&pdas.short_mint, &env.payer.pubkey());

            let mint_ix = Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::MintCompleteSet {
                    user: env.payer.pubkey(),
                    market: pdas.market,
                    settlement_vault: pdas.settlement_vault,
                    long_mint: pdas.long_mint,
                    short_mint: pdas.short_mint,
                    user_usdc,
                    user_long,
                    user_short,
                    token_program: spl_token::ID,
                    token_2022_program: spl_token_2022::ID,
                }
                .to_account_metas(None),
                data: vise::instruction::MintCompleteSet { qty: 17 }.data(),
            };
            env.svm
                .send_transaction(Transaction::new_signed_with_payer(
                    &[mint_ix],
                    Some(&env.payer.pubkey()),
                    &[&env.payer],
                    env.svm.latest_blockhash(),
                ))
                .unwrap();

            // Update Custody at exact epoch_end with base_rate + delta_rate
            let end_ts = start_ts + duration;
            c_bytes[OFFSET_CUMULATIVE_INTEREST_RATE..OFFSET_CUMULATIVE_INTEREST_RATE + 16]
                .copy_from_slice(&encode_u128_le(base_rate + *delta_rate));
            c_bytes[OFFSET_LAST_UPDATE..OFFSET_LAST_UPDATE + 8]
                .copy_from_slice(&end_ts.to_le_bytes());
            env.set_mainnet_custody(custody, &c_bytes);
            env.set_time(end_ts);

            let settle_ix = Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::Settle {
                    settler: env.payer.pubkey(),
                    market: pdas.market,
                    custody,
                    creator: env.payer.pubkey(),
                }
                .to_account_metas(None),
                data: vise::instruction::Settle {}.data(),
            };
            env.svm
                .send_transaction(Transaction::new_signed_with_payer(
                    &[settle_ix],
                    Some(&env.payer.pubkey()),
                    &[&env.payer],
                    env.svm.latest_blockhash(),
                ))
                .unwrap();

            let m = env.load_market(&pdas.market);
            assert_eq!(m.payout_long, *exp_long, "failed long payout in {label}");
            assert_eq!(m.payout_short, *exp_short, "failed short payout in {label}");
            assert_eq!(m.payout_long + m.payout_short, m.r_max);

            // Both redemptions must succeed even when payout_long == 0 or payout_short == 0!
            let rl = Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::RedeemLong {
                    user: env.payer.pubkey(),
                    market: pdas.market,
                    settlement_vault: pdas.settlement_vault,
                    long_mint: pdas.long_mint,
                    user_usdc,
                    user_long,
                    token_program: spl_token::ID,
                    token_2022_program: spl_token_2022::ID,
                }
                .to_account_metas(None),
                data: vise::instruction::RedeemLong { qty: 17 }.data(),
            };
            let rs = Instruction {
                program_id: vise::ID,
                accounts: vise::accounts::RedeemShort {
                    user: env.payer.pubkey(),
                    market: pdas.market,
                    settlement_vault: pdas.settlement_vault,
                    short_mint: pdas.short_mint,
                    user_usdc,
                    user_short,
                    token_program: spl_token::ID,
                    token_2022_program: spl_token_2022::ID,
                }
                .to_account_metas(None),
                data: vise::instruction::RedeemShort { qty: 17 }.data(),
            };
            env.svm
                .send_transaction(Transaction::new_signed_with_payer(
                    &[rl, rs],
                    Some(&env.payer.pubkey()),
                    &[&env.payer],
                    env.svm.latest_blockhash(),
                ))
                .unwrap();

            assert_eq!(
                env.spl_balance(&pdas.settlement_vault),
                0,
                "vault not 0 in {label}"
            );
            assert_eq!(env.token2022_mint(&pdas.long_mint).supply, 0);
            assert_eq!(env.token2022_mint(&pdas.short_mint).supply, 0);
        }
    }

    #[test]
    fn decaying_bounty_late_settlement_and_devnet_mirror_program_end_to_end() {
        let start_ts = 1_810_000_000i64;
        let mut env = TestEnv::new(start_ts);
        let canonical_sol = sol_custody_pubkey();

        // 1. Initialize devnet mirror PDA and upload real USDC/SOL Custody bytes in 2 packet-safe chunks
        let (mirror_pda, _) = Pubkey::find_program_address(
            &[
                b"custody_mirror",
                env.payer.pubkey().as_ref(),
                canonical_sol.as_ref(),
            ],
            &vise_custody_mirror::ID,
        );

        let init_m = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::InitializeMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::InitializeMirror {
                canonical_custody: canonical_sol,
            }
            .data(),
        };
        let chunk1 = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::ModifyMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::WriteCustodyBytes {
                offset: 0,
                chunk: USDC_MAINNET_BYTES[0..600].to_vec(),
            }
            .data(),
        };
        let chunk2 = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::ModifyMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::WriteCustodyBytes {
                offset: 600,
                chunk: USDC_MAINNET_BYTES[600..1117].to_vec(),
            }
            .data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[init_m, chunk1, chunk2],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        // Set mirror rate state at start_ts
        let upd_init = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::ModifyMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::UpdateRateState {
                cumulative_interest_rate_le: encode_u128_le(500_000_000),
                last_update: start_ts,
                assets_owned: 93_578_508_594_774,
                assets_locked: 13_388_518_086_565,
            }
            .data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[upd_init],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        // Mainnet adapter MUST reject mirror_pda (strict owner isolation!)
        let pdas = derive_market_pdas(&mirror_pda, start_ts);
        let bad_init = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::InitializeMarket {
                creator: env.payer.pubkey(),
                custody: mirror_pda,
                market: pdas.market,
                usdc_mint: env.usdc_mint,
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
                    epoch_start_seed: start_ts,
                    epoch_duration_secs: 600,
                    notional_per_contract: 100_000_000,
                    cap_bps: 100,
                    min_order_qty: 1,
                    max_drift_secs: 180,
                    keeper_bounty_lamports: 30_000_000,
                    adapter_version: ADAPTER_JUPITER_MAINNET,
                },
            }
            .data(),
        };
        assert!(env
            .svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[bad_init],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .is_err());

        // Devnet mirror adapter succeeds! Test 50% bounty decay at drift=105s AND late_settled at drift=200s
        let bounty = 30_000_000u64;
        let ok_init = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::InitializeMarket {
                creator: env.payer.pubkey(),
                custody: mirror_pda,
                market: pdas.market,
                usdc_mint: env.usdc_mint,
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
                    epoch_start_seed: start_ts,
                    epoch_duration_secs: 600,
                    notional_per_contract: 100_000_000,
                    cap_bps: 100,
                    min_order_qty: 1,
                    max_drift_secs: 180,
                    keeper_bounty_lamports: bounty,
                    adapter_version: ADAPTER_DEVNET_MIRROR,
                },
            }
            .data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[ok_init],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        // Advance past epoch_end by 200s (> max_drift_secs=180) and update mirror last_update = epoch_end + 200
        let late_ts = start_ts + 600 + 200;
        env.set_time(late_ts);
        let upd_late = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::ModifyMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::UpdateRateState {
                cumulative_interest_rate_le: encode_u128_le(502_500_000),
                last_update: late_ts,
                assets_owned: 93_578_508_594_774,
                assets_locked: 13_388_518_086_565,
            }
            .data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[upd_late],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        let keeper = Keypair::new();
        env.svm.airdrop(&keeper.pubkey(), 1_000_000_000).unwrap();
        let creator_before = env.svm.get_account(&env.payer.pubkey()).unwrap().lamports;
        let keeper_before = env.svm.get_account(&keeper.pubkey()).unwrap().lamports;

        let settle_ix = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::Settle {
                settler: keeper.pubkey(),
                market: pdas.market,
                custody: mirror_pda,
                creator: env.payer.pubkey(),
            }
            .to_account_metas(None),
            data: vise::instruction::Settle {}.data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[settle_ix],
                Some(&keeper.pubkey()),
                &[&keeper],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        let creator_after = env.svm.get_account(&env.payer.pubkey()).unwrap().lamports;
        let keeper_after = env.svm.get_account(&keeper.pubkey()).unwrap().lamports;
        assert_eq!(creator_after - creator_before, bounty); // 100% refunded to creator!
        assert_eq!(keeper_before - keeper_after, 5_000); // Keeper got 0 bounty, only paid tx fee

        let m = env.load_market(&pdas.market);
        assert_eq!(m.settlement_drift_secs, 200);
        assert_eq!(m.late_settled, 1);
        assert_eq!(m.keeper_bounty_paid, 0);
        assert_eq!(m.creator_bounty_refunded, bounty);
        assert_eq!(m.payout_long, 250_000); // $0.25 on $100 notional (2.5M rate delta)
        assert_eq!(m.payout_short, 750_000);

        // Second mirror market: verify exact 50% linear bounty split on-chain at drift = 105s (<= max_drift_secs = 180s)
        let start2 = late_ts + 100;
        env.set_time(start2);
        let upd2_init = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::ModifyMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::UpdateRateState {
                cumulative_interest_rate_le: encode_u128_le(600_000_000),
                last_update: start2,
                assets_owned: 93_578_508_594_774,
                assets_locked: 13_388_518_086_565,
            }
            .data(),
        };
        let pdas2 = derive_market_pdas(&mirror_pda, start2);
        let init2 = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::InitializeMarket {
                creator: env.payer.pubkey(),
                custody: mirror_pda,
                market: pdas2.market,
                usdc_mint: env.usdc_mint,
                settlement_vault: pdas2.settlement_vault,
                long_mint: pdas2.long_mint,
                short_mint: pdas2.short_mint,
                token_program: spl_token::ID,
                token_2022_program: spl_token_2022::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: vise::instruction::InitializeMarket {
                params: InitializeMarketParams {
                    epoch_start_seed: start2,
                    epoch_duration_secs: 600,
                    notional_per_contract: 100_000_000,
                    cap_bps: 100,
                    min_order_qty: 1,
                    max_drift_secs: 180,
                    keeper_bounty_lamports: bounty,
                    adapter_version: ADAPTER_DEVNET_MIRROR,
                },
            }
            .data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[upd2_init, init2],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        let mid_ts = start2 + 600 + 105; // drift == 105s => exact 50% / 50% split
        env.set_time(mid_ts);
        let upd2_mid = Instruction {
            program_id: vise_custody_mirror::ID,
            accounts: vise_custody_mirror::accounts::ModifyMirror {
                authority: env.payer.pubkey(),
                mirror: mirror_pda,
            }
            .to_account_metas(None),
            data: vise_custody_mirror::instruction::UpdateRateState {
                cumulative_interest_rate_le: encode_u128_le(605_000_000),
                last_update: mid_ts,
                assets_owned: 93_578_508_594_774,
                assets_locked: 13_388_518_086_565,
            }
            .data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[upd2_mid],
                Some(&env.payer.pubkey()),
                &[&env.payer],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        let creator2_before = env.svm.get_account(&env.payer.pubkey()).unwrap().lamports;
        let keeper2_before = env.svm.get_account(&keeper.pubkey()).unwrap().lamports;
        let settle2_ix = Instruction {
            program_id: vise::ID,
            accounts: vise::accounts::Settle {
                settler: keeper.pubkey(),
                market: pdas2.market,
                custody: mirror_pda,
                creator: env.payer.pubkey(),
            }
            .to_account_metas(None),
            data: vise::instruction::Settle {}.data(),
        };
        env.svm
            .send_transaction(Transaction::new_signed_with_payer(
                &[settle2_ix],
                Some(&keeper.pubkey()),
                &[&keeper],
                env.svm.latest_blockhash(),
            ))
            .unwrap();

        let creator2_after = env.svm.get_account(&env.payer.pubkey()).unwrap().lamports;
        let keeper2_after = env.svm.get_account(&keeper.pubkey()).unwrap().lamports;
        assert_eq!(creator2_after - creator2_before, 15_000_000);
        assert_eq!(keeper2_after - keeper2_before, 15_000_000 - 5_000);
        let m2 = env.load_market(&pdas2.market);
        assert_eq!(m2.settlement_drift_secs, 105);
        assert_eq!(m2.late_settled, 0);
        assert_eq!(m2.keeper_bounty_paid, 15_000_000);
        assert_eq!(m2.creator_bounty_refunded, 15_000_000);
    }
}
