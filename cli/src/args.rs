//! Command-line argument definitions.
//!
//! Account arguments are raw text: an address (64 hex, or base58) or an LNS name. They are
//! resolved at the moment of the action by `vesting_sdk::names`.

use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use std::str::FromStr;

/// An account address or an LNS name. Validation happens during resolution.
#[derive(Clone, Debug)]
pub struct AccountArg(pub String);

impl FromStr for AccountArg {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.trim().is_empty() {
            return Err("an account or name cannot be empty".to_string());
        }
        Ok(AccountArg(text.to_string()))
    }
}

impl AccountArg {
    pub fn text(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum KindArg {
    Linear,
    CliffLinear,
    Milestone,
}

#[derive(Parser, Debug)]
#[command(
    name = "vesting",
    about = "Create and manage RFP-017 vesting schedules"
)]
pub struct Cli {
    /// JSON file holding the in-memory ledger.
    #[arg(long, global = true, default_value = "vesting-state.json")]
    pub state: PathBuf,

    /// Use this time (milliseconds) instead of the system clock.
    #[arg(long, global = true)]
    pub now: Option<u64>,

    /// Network profile name (`lez-testnet`) or path to a JSON profile (sets default RPC,
    /// zone ID, program IDs and LNS registry; explicit flags override).
    #[arg(long, global = true)]
    pub profile: Option<String>,

    /// LEZ sequencer URL. With --wallet, selects the real LEZ backend; JSON stays default.
    #[arg(long, global = true)]
    pub network: Option<String>,

    /// Expected LEZ v0.4.1 zone ID (64 hex chars) for zone-bound signing and `getZoneId` checks.
    #[arg(long, global = true)]
    pub zone_id: Option<String>,

    /// Wallet directory holding wallet_config.json and storage.json (for --network / --profile).
    #[arg(long, global = true)]
    pub wallet: Option<PathBuf>,

    /// Deployed vesting program account (required with --network unless set in --profile).
    #[arg(long, global = true)]
    pub program: Option<AccountArg>,

    /// Clock ELF for private claims on LEZ (the clock is a builtin program).
    #[arg(long, global = true)]
    pub clock_elf: Option<PathBuf>,

    /// The 0.4 token program, for token schedules (`--token` other than zero) on LEZ.
    #[arg(long, global = true)]
    pub token_program: Option<AccountArg>,

    /// Logos's Associated Token Account (ATA) program (`programs.ata` in the network profile).
    #[arg(long, global = true)]
    pub ata_program: Option<AccountArg>,

    /// Token schedules on LEZ: native LEZ the creator deposits to sponsor private-claim fees.
    #[arg(long, global = true, default_value_t = 0)]
    pub sponsor_deposit: u128,

    /// Token schedules on LEZ: native LEZ paid to each private claim from that deposit.
    #[arg(long, global = true, default_value_t = 0)]
    pub sponsor_per_claim: u128,

    /// LEZ: the most execution gas a public transaction may declare (the wallet's default is
    /// 2,000,000; LEZ v0.4.1's cap is 10,000,000). Large batches need more than the default.
    #[arg(long, global = true)]
    pub gas_limit: Option<u64>,

    /// LEZ: simulate the transaction and print the wallet's report (cycles, bytes, fee).
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Local file mapping SDK ids to on-chain schedule accounts (LEZ backend).
    #[arg(long, global = true, default_value = "vesting-lez-ids.json")]
    pub lez_map: PathBuf,

    /// Deployed LNS program account, needed only when an argument is a name.
    #[arg(long, global = true)]
    pub lns: Option<AccountArg>,

    /// RPC endpoint for LNS lookups (defaults to --network when present).
    #[arg(long, global = true)]
    pub lns_rpc: Option<String>,

    /// Local name book for reverse lookups in show/list/events.
    #[arg(long, global = true, default_value = "vesting-names.json")]
    pub names: PathBuf,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create one vesting schedule.
    Create {
        #[arg(long)]
        creator: AccountArg,
        #[arg(long)]
        beneficiary: AccountArg,
        #[arg(long)]
        token: AccountArg,
        #[arg(long)]
        total: u128,
        #[arg(long, value_enum)]
        kind: KindArg,
        #[arg(long)]
        start: Option<u64>,
        #[arg(long)]
        cliff: Option<u64>,
        #[arg(long)]
        end: Option<u64>,
        #[arg(long = "tranche")]
        tranches: Vec<u128>,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        cancelable: bool,
        #[arg(long, default_value_t = false, action = clap::ArgAction::Set)]
        transferable: bool,
        #[arg(long)]
        cancel_authority: Option<AccountArg>,
        #[arg(long)]
        milestone_authority: Option<AccountArg>,
        /// Skip the confirmation prompt (required for LNS names when not in a terminal).
        #[arg(long)]
        yes: bool,
        /// Override safety refusals (end in the past, >90% vested at creation, or times before 2001).
        #[arg(long)]
        yes_really: bool,
    },

    /// Create several schedules from a JSON file.
    CreateBatch {
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Skip the confirmation prompt (required for LNS names when not in a terminal).
        #[arg(long)]
        yes: bool,
        /// Override safety refusals (end in the past, >90% vested at creation, or times before 2001).
        #[arg(long)]
        yes_really: bool,
    },

    /// Show how much is claimable now, and when the next unlock is.
    Claimable { schedule: u64 },

    /// Pre-claim summary: claimable now, the simulated fee of the claim (on LEZ) and whether its
    /// payer can pay it, the next unlock. Sends nothing.
    Summary {
        schedule: u64,
        /// Summarise a public claim to an explicit public account (instead of the default destination).
        #[arg(long, conflicts_with = "to_private")]
        to: Option<AccountArg>,
        /// Summarise a private claim to this private account instead of a public claim.
        #[arg(long)]
        to_private: Option<AccountArg>,
        /// Act as this account (defaults to the beneficiary).
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Claim everything currently vested.
    Claim {
        schedule: u64,
        /// Claim publicly to an explicit public account (default token claims go to `token_account_for`).
        #[arg(long, conflicts_with = "to_private")]
        to: Option<AccountArg>,
        /// Claim to this private account instead of a public one.
        #[arg(long)]
        to_private: Option<AccountArg>,
        /// Skip the privacy confirmation prompt.
        #[arg(long)]
        yes: bool,
        /// Act as this account (defaults to the beneficiary).
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Cancel a schedule and refund the unvested balance.
    Cancel {
        schedule: u64,
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Make a cancelable schedule irrevocable.
    MakeIrrevocable {
        schedule: u64,
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Signal one milestone tranche.
    SignalMilestone {
        schedule: u64,
        index: usize,
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Transfer the beneficiary rights to another account.
    Transfer {
        schedule: u64,
        new_beneficiary: AccountArg,
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Add native LEZ (>= per_claim) to an active sponsored token schedule's fee float.
    FloatTopUp {
        schedule: u64,
        amount: u128,
        /// Paying public account (required; never defaults silently to the creator).
        #[arg(long, alias = "as-account")]
        payer: AccountArg,
        /// Skip the confirmation prompt (required when not in a terminal).
        #[arg(long)]
        yes: bool,
    },

    /// Creator: withdraw the remaining fee float when tokens are left unclaimed for more than 365
    /// days after end (or after cancellation; or, for a milestone schedule, 365 days with no state
    /// change). The float goes back to the creator automatically with the last claim (a later
    /// float-withdraw gets code 29).
    FloatWithdraw {
        schedule: u64,
        /// Acting account (defaults to the schedule's creator).
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// Show the full state of one schedule.
    Show { schedule: u64 },

    /// LEZ: the wallet's own command line (accounts, transfers, `program-loader deploy`, ...).
    Wallet {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    /// LEZ: print `<image id> <segments> <path>` for each guest ELF (offline; the deploy kit's
    /// image gate and segment count).
    ImageId {
        #[arg(required = true)]
        elfs: Vec<PathBuf>,
    },

    /// LEZ: deploy a program ELF (updatable unless --immutable); prints its id and image id.
    Deploy {
        #[arg(long)]
        elf: PathBuf,
        #[arg(long)]
        payer: AccountArg,
        #[arg(long)]
        immutable: bool,
    },

    /// LEZ: a new token of `--token-program` with its whole supply in `--holder` (dev and tests).
    TokenNew {
        #[arg(long)]
        holder: AccountArg,
        #[arg(long)]
        supply: u128,
        #[arg(long, default_value = "Vesting test token")]
        name: String,
    },

    /// LEZ: an empty holding of `--definition` on `--account` (public signer or private account).
    TokenInit {
        #[arg(long)]
        definition: AccountArg,
        #[arg(long)]
        account: AccountArg,
    },

    /// Print the fixed token account (receive address) for `<definition>` and `[--owner]`,
    /// optionally creating it on chain with `--create` (fee shown via dry run first).
    TokenAccount {
        /// Token definition account (base58, hex or LNS name).
        definition: AccountArg,
        /// Owner public account (defaults to the wallet's first public account on LEZ).
        #[arg(long)]
        owner: Option<AccountArg>,
        /// Create the fixed token account on chain via `ata_core::Message::Create`.
        #[arg(long)]
        create: bool,
        /// Fee payer public account for `--create` (defaults to `--owner`).
        #[arg(long)]
        fee_payer: Option<AccountArg>,
    },

    /// LEZ: native (and with --token-program, token) balance of an account.
    Balance { account: AccountArg },

    /// LEZ: the on-chain account of a schedule id.
    Address { schedule: u64 },

    /// LEZ: give an existing on-chain schedule account a local id.
    Import { account: AccountArg },

    /// LEZ: initialize the write-once canonical token program config PDA `(C, V)` (signed by the
    /// program header key `(V, V)`; uses `--token-program` or `--profile`).
    InitConfig {
        /// Optional fee payer account (defaults to the program header key).
        #[arg(long)]
        payer: Option<AccountArg>,
        /// Sign as this account instead of the program header key (negative tests).
        #[arg(long)]
        as_account: Option<AccountArg>,
    },

    /// LEZ: read and print the on-chain canonical token program config PDA `(C, V)`.
    ShowConfig,

    /// Read-only: check whether a transaction hash has been included on chain.
    ShowTx { hash: String },

    /// List all schedules, optionally filtered by creator or beneficiary.
    List {
        #[arg(long)]
        creator: Option<AccountArg>,
        #[arg(long)]
        beneficiary: Option<AccountArg>,
    },
}
