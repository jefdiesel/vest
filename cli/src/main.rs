//! CLI for RFP-017 vesting: a JSON-file backend for trying the rules, the LEZ chain with
//! `--network`/`--wallet` (feature `lez`).

mod args;
mod backend;
mod batch;
mod render;

use args::{AccountArg, Cli, Command, KindArg};
use backend::{Backend, JsonFileBackend, ScheduleId};
use clap::Parser;
use std::fs;
use std::io::{self, IsTerminal, Write};
use vesting_core::{
    cancel, claim, create, create_batch, make_irrevocable, signal_milestone, transfer_beneficiary,
    CreateParams, Event, Schedule, ScheduleKind, VestingError,
};
use vesting_sdk::names::{self, NameBook, NameError, RpcClient as Client};
use vesting_sdk::network::{self as net_profile, NetworkProfile};
#[cfg(feature = "lez")]
use vesting_sdk::LezBackend;
use vesting_sdk::{AccountRef, PreClaimSummary};

fn exit_code_for_error(message: &str) -> i32 {
    if message.starts_with("not confirmed yet: transaction ")
        || message.contains("It may still be included.")
    {
        2
    } else {
        1
    }
}

fn format_backend_error(error: &vesting_sdk::BackendError) -> String {
    vesting_sdk::lez::format_timeout_submit_error(error).unwrap_or_else(|| error.to_string())
}

fn main() {
    let cli = Cli::parse();
    match execute(&cli) {
        Ok(lines) => {
            for line in lines {
                println!("{}", line);
            }
        }
        Err(message) => {
            eprintln!("{}", message);
            std::process::exit(exit_code_for_error(&message));
        }
    }
}

fn build_kind(
    kind: KindArg,
    start: Option<u64>,
    cliff: Option<u64>,
    end: Option<u64>,
    tranches: &[u128],
) -> Result<ScheduleKind, String> {
    match kind {
        KindArg::Linear => Ok(ScheduleKind::Linear {
            start: start.ok_or("--start is required for a linear schedule")?,
            end: end.ok_or("--end is required for a linear schedule")?,
        }),
        KindArg::CliffLinear => Ok(ScheduleKind::CliffLinear {
            start: start.ok_or("--start is required for a cliff-linear schedule")?,
            cliff: cliff.ok_or("--cliff is required for a cliff-linear schedule")?,
            end: end.ok_or("--end is required for a cliff-linear schedule")?,
        }),
        KindArg::Milestone => {
            if tranches.is_empty() {
                return Err("at least one --tranche is required for a milestone schedule".into());
            }
            Ok(ScheduleKind::Milestone {
                tranches: tranches.to_vec(),
            })
        }
    }
}

fn core_error(error: VestingError) -> String {
    render::error(&error)
}

/// LNS configuration and the local reverse-lookup book for one command.
struct NamesCtx {
    client: Option<Client>,
    lns: Option<vesting_core::AccountId>,
    book: NameBook,
    path: std::path::PathBuf,
    now: u64,
    resolved_names: Vec<(String, vesting_core::AccountId)>,
    program_accounts: Vec<vesting_core::AccountId>,
}

impl NamesCtx {
    fn from_cli(cli: &Cli, profile: Option<&NetworkProfile>) -> Result<Self, String> {
        let book = NameBook::open(&cli.names)?;
        let effective_rpc = cli
            .lns_rpc
            .as_deref()
            .or(cli.network.as_deref())
            .or_else(|| profile.map(|p| p.rpc.as_str()).filter(|s| !s.is_empty()));
        let lns_id = match &cli.lns {
            Some(arg) => Some(parse_address(arg.text())?),
            None => profile.and_then(|p| p.lns_registry),
        };
        let (client, lns) = match (lns_id, effective_rpc) {
            (Some(id), Some(url)) => (Some(names::http_client(url)), Some(id)),
            (Some(_), None) => {
                return Err("--lns needs --lns-rpc <url>, --network <url>, or --profile".into());
            }
            (None, _) => (None, None),
        };
        let mut program_accounts = Vec::new();
        for opt in [
            cli.program.as_ref(),
            cli.token_program.as_ref(),
            cli.ata_program.as_ref(),
            cli.lns.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(id) = names::parse_address(opt.text()) {
                program_accounts.push(id);
            }
        }
        if let Some(p) = profile {
            for id in [p.vesting, p.token, p.ata, p.lns_registry]
                .into_iter()
                .flatten()
            {
                program_accounts.push(id);
            }
            for legacy in &p.vesting_legacy {
                program_accounts.push(legacy.id);
                if let Some(tp) = legacy.token {
                    program_accounts.push(tp);
                }
            }
        }
        #[cfg(feature = "lez")]
        {
            let mut vest_ids = Vec::new();
            if let Some(arg) = &cli.program {
                if let Some(id) = names::parse_address(arg.text()) {
                    vest_ids.push(id);
                }
            }
            if let Some(id) = profile.and_then(|p| p.vesting) {
                vest_ids.push(id);
            }
            for id in vest_ids {
                if id != [0u8; 32] {
                    program_accounts.push(vesting_sdk::lez::config_account(id));
                }
            }
        }
        Ok(Self {
            client,
            lns,
            book,
            path: cli.names.clone(),
            now: cli.now.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64
            }),
            resolved_names: Vec::new(),
            program_accounts,
        })
    }

    fn resolve_text(&mut self, text: &str) -> Result<vesting_core::AccountId, String> {
        let client = self.client.as_ref();
        let lns = self.lns;
        let (id, name) = names::resolve(client, lns, &mut self.book, text, self.now)
            .map_err(|error: NameError| error.to_string())?;
        // Print before the action so a mistyped name cannot silently pay a stranger.
        if let Some(name) = name {
            println!("{} resolves to {}", name, names::base58(&id));
            self.resolved_names.push((name, id));
        }
        Ok(id)
    }

    fn resolve(&mut self, arg: &AccountArg) -> Result<vesting_core::AccountId, String> {
        self.resolve_text(arg.text())
    }

    fn resolve_public_role(
        &mut self,
        arg: &AccountArg,
        field: &str,
    ) -> Result<vesting_core::AccountId, String> {
        if arg.text().trim().starts_with("Private/") {
            return Err(format!(
                "{field}: a private account cannot hold a schedule role (clock-reading operations must be public); use a public address"
            ));
        }
        self.resolve(arg)
    }

    fn display(&self, account: &vesting_core::AccountId) -> String {
        self.book.display(account)
    }

    fn display_full(&self, account: &vesting_core::AccountId) -> String {
        let addr = names::base58(account);
        match self.book.label(account) {
            Some(name) => format!("{} ({})", name, addr),
            None => addr,
        }
    }

    fn has_resolved_names(&self) -> bool {
        !self.resolved_names.is_empty()
    }

    fn save(&self) -> Result<(), String> {
        self.book.save(&self.path)
    }
}

fn parse_address(text: &str) -> Result<vesting_core::AccountId, String> {
    names::parse_address(text).ok_or_else(|| format!("bad LNS program address '{}'", text))
}

/// The pre-claim summary (claimable, simulated fee, fee check) of a claim by `caller` to `destination`.
fn summary_of<B: Backend>(
    backend: &mut B,
    id: ScheduleId,
    caller: vesting_core::AccountId,
    destination: AccountRef,
) -> Result<PreClaimSummary, String> {
    vesting_sdk::pre_claim_summary(backend, id, caller, destination).map_err(|error| match error {
        vesting_sdk::SdkError::Core(error) => claim_failure(error),
        other => format!("error: {}", other.message()),
    })
}

/// Resolve the ATA program ID for the CLI: `--ata-program`, else `profile.ata`, else the built-in
/// profile's `programs.ata` on the official testnet. Never hard-coded.
fn resolve_ata_program_for_cli(
    cli: &Cli,
    profile: Option<&NetworkProfile>,
    rpc: Option<&str>,
    ctx: &mut NamesCtx,
) -> Result<Option<vesting_core::AccountId>, String> {
    if let Some(arg) = &cli.ata_program {
        return Ok(Some(ctx.resolve(arg)?));
    }
    if let Some(id) = profile.and_then(|p| p.ata) {
        return Ok(Some(id));
    }
    if rpc.is_some_and(net_profile::is_official_testnet_rpc) {
        return Ok(net_profile::default_profile().ata);
    }
    Ok(None)
}

/// `--network` (or `--profile`) + `--wallet` select the LEZ backend; the JSON file stays default.
fn execute(cli: &Cli) -> Result<Vec<String>, String> {
    let profile = match &cli.profile {
        Some(spec) => Some(net_profile::load_profile(spec)?),
        None => None,
    };
    let mut ctx = NamesCtx::from_cli(cli, profile.as_ref())?;
    let result = execute_with(cli, profile.as_ref(), &mut ctx);
    // Keep name → address mappings even when an action was refused: resolving
    // a name never sends anything by itself.
    ctx.save()?;
    result
}

fn resolve_zone_id(
    cli: &Cli,
    profile: Option<&NetworkProfile>,
    rpc: &str,
) -> Result<Option<[u8; 32]>, String> {
    if let Some(explicit) = &cli.zone_id {
        return net_profile::parse_hex32(explicit, "--zone-id").map(Some);
    }
    if let Some(profile) = profile {
        // Only apply the profile's zone pin if the RPC was not overridden to another endpoint.
        if cli.network.as_deref().map_or(true, |network| {
            network.trim_end_matches('/') == profile.rpc.trim_end_matches('/')
        }) {
            return profile.zone_id_bytes();
        }
    }
    // Fail closed when targeting the official testnet RPC without an explicit --zone-id.
    let official = net_profile::default_profile();
    if rpc.trim_end_matches('/') == official.rpc.trim_end_matches('/') {
        return official.zone_id_bytes();
    }
    Ok(None)
}

/// The token program for `program` (`None`: the default deployment): an earlier Vest deployment
/// (`programs.vesting_legacy`) keeps its own, and `--token-program` is checked against it.
#[cfg_attr(not(feature = "lez"), allow(dead_code))]
fn resolve_token_program_for_cli(
    cli: &Cli,
    profile: Option<&NetworkProfile>,
    rpc: Option<&str>,
    ctx: &mut NamesCtx,
    program: Option<&vesting_core::AccountId>,
) -> Result<Option<vesting_core::AccountId>, String> {
    let explicit = match &cli.token_program {
        Some(account) => Some(ctx.resolve(account)?),
        None => None,
    };
    net_profile::resolve_token_program_for(explicit, profile, rpc, cli.network.is_some(), program)
}

fn same_rpc(a: &str, b: &str) -> bool {
    a.trim()
        .trim_end_matches('/')
        .eq_ignore_ascii_case(b.trim().trim_end_matches('/'))
}

/// The profile that names `rpc`'s Vest deployments: `--profile` when it is for `rpc`, else the
/// built-in one when `rpc` is the official testnet.
fn deployments_profile(
    cli: &Cli,
    profile: Option<&NetworkProfile>,
    rpc: &str,
) -> Option<NetworkProfile> {
    if let Some(p) = profile {
        if cli.network.as_deref().map_or(true, |n| same_rpc(n, &p.rpc)) {
            return Some(p.clone());
        }
    }
    net_profile::is_official_testnet_rpc(rpc).then(net_profile::default_profile)
}

/// The Vest program to use when `--program` is not given: the profile's, or the built-in
/// profile's on the official testnet. This is always the current deployment, never an earlier
/// one.
fn default_vesting_program(
    profile: Option<&NetworkProfile>,
    rpc: &str,
) -> Option<vesting_core::AccountId> {
    profile.and_then(|p| p.vesting).or_else(|| {
        net_profile::is_official_testnet_rpc(rpc)
            .then(|| net_profile::default_profile().vesting)
            .flatten()
    })
}

/// An earlier Vest deployment (`programs.vesting_legacy`) keeps its schedules: they can be read,
/// claimed and cancelled. No new schedule is made there: `create` and `create-batch` are refused
/// with the program to use instead.
fn refuse_new_schedules_on_legacy(
    cli: &Cli,
    profile: Option<&NetworkProfile>,
    rpc: &str,
    program: &vesting_core::AccountId,
) -> Result<(), String> {
    if !matches!(
        cli.command,
        Command::Create { .. } | Command::CreateBatch { .. }
    ) {
        return Ok(());
    }
    let Some(deployments) = deployments_profile(cli, profile, rpc) else {
        return Ok(());
    };
    if !deployments.is_legacy(program) {
        return Ok(());
    }
    let current = deployments
        .vesting
        .map(|id| names::base58(&id))
        .unwrap_or_else(|| "the network's current Vest program".to_string());
    Err(format!(
        "{} is an earlier Vest deployment: its schedules can still be read, claimed and cancelled, but no new schedule is made there. Create it on Vest's current program, {}, by leaving out --program.",
        names::base58(program),
        current
    ))
}

#[cfg(feature = "lez")]
fn render_config_lines(
    program: [u8; 32],
    config: [u8; 32],
    state: Option<vesting_sdk::lez::program::ConfigState>,
) -> Vec<String> {
    let mut lines = vec![
        format!(
            "program: {} ({})",
            names::base58(&program),
            hex::encode(program)
        ),
        format!(
            "config: {} ({})",
            names::base58(&config),
            hex::encode(config)
        ),
    ];
    match state {
        Some(cfg) => {
            let tp = cfg.token_program.into_value();
            lines.push("status: initialized".to_string());
            lines.push(format!(
                "token_program: {} ({})",
                names::base58(&tp),
                hex::encode(tp)
            ));
        }
        None => {
            lines.push(
                "status: uninitialized (token schedules are disabled until init-config runs)"
                    .to_string(),
            );
        }
    }
    lines
}

fn execute_with(
    cli: &Cli,
    profile: Option<&NetworkProfile>,
    ctx: &mut NamesCtx,
) -> Result<Vec<String>, String> {
    if let Command::ImageId { elfs } = &cli.command {
        #[cfg(feature = "lez")]
        return elfs
            .iter()
            .map(|path| {
                let elf =
                    fs::read(path).map_err(|error| format!("{}: {}", path.display(), error))?;
                let (id, segments) = vesting_sdk::lez::image_id(&elf)
                    .map_err(|error| format!("{}: {}", path.display(), error))?;
                Ok(format!("{id} {segments} {}", path.display()))
            })
            .collect();
        #[cfg(not(feature = "lez"))]
        {
            let _ = elfs;
            return Err("image-id needs the CLI built with --features lez".into());
        }
    }
    let network_url = cli
        .network
        .as_deref()
        .or_else(|| profile.map(|p| p.rpc.as_str()).filter(|s| !s.is_empty()));
    if let Command::ShowTx { hash } = &cli.command {
        let default_rpc;
        let rpc = match network_url {
            Some(url) => url,
            None => {
                default_rpc = net_profile::default_profile().rpc;
                default_rpc.as_str()
            }
        };
        if rpc.is_empty() {
            return Err("show-tx needs --network <url> or --profile".into());
        }
        let Some(status) = vesting_sdk::lez::fetch_tx_status(rpc, hash)? else {
            return Err(format!(
                "not confirmed yet: transaction {}; check again with `vesting show-tx {}`",
                hash.trim(),
                hash.trim()
            ));
        };
        let tip = vesting_sdk::lez::fetch_last_block_id(rpc).ok();
        let is_final = tip.is_some_and(|t| vesting_sdk::lez::is_tx_final(status.block, t));
        let status_text = if is_final {
            match status.reverted {
                Some(true) => "reverted".to_string(),
                Some(false) => "applied".to_string(),
                None => "included".to_string(),
            }
        } else {
            match status.reverted {
                Some(true) => format!("reverted in block {} (not final yet)", status.block),
                _ => format!("included in block {} (not final yet)", status.block),
            }
        };
        let mut lines = vec![
            format!("transaction {}", status.hash),
            format!("block {}", status.block),
            format!("status: {}", status_text),
        ];
        if let Some(t) = tip {
            let depth = vesting_sdk::lez::tx_confirmations(status.block, t);
            lines.push(format!(
                "confirmations: {depth} (tip block {t}; final at {})",
                vesting_sdk::lez::TX_FINALITY_DEPTH
            ));
        }
        if let Some(ts) = status.timestamp {
            lines.push(format!("timestamp: {}", render::utc(ts)));
        }
        if !status.accounts.is_empty() {
            lines.push(format!("accounts: {}", status.accounts.join(", ")));
        }
        return Ok(lines);
    }
    if matches!(cli.command, Command::ShowConfig) && network_url.is_some() && cli.wallet.is_none() {
        #[cfg(feature = "lez")]
        {
            let network = network_url.expect("checked is_some");
            let program = match &cli.program {
                Some(account) => ctx.resolve(account)?,
                None => default_vesting_program(profile, network).ok_or(
                    "--program <account> is required with --network (not yet set in profile)",
                )?,
            };
            let cfg_state = vesting_sdk::lez::fetch_on_chain_config(network, program)?;
            let cfg_account = vesting_sdk::lez::config_account(program);
            return Ok(render_config_lines(program, cfg_account, cfg_state));
        }
        #[cfg(not(feature = "lez"))]
        {
            return Err(
                "this CLI was built without the `lez` feature: rebuild with --features lez".into(),
            );
        }
    }
    if let Command::TokenAccount {
        definition,
        owner,
        create,
        fee_payer: _,
    } = &cli.command
    {
        if cli.wallet.is_none() {
            if *create {
                return Err(
                    "token-account --create needs the LEZ backend (--network or --profile, and --wallet)"
                        .into(),
                );
            }
            let def = ctx.resolve(definition)?;
            let owner = match owner {
                Some(arg) => ctx.resolve_public_role(arg, "--owner")?,
                None => {
                    return Err(
                        "pass --owner <account> (or pass --wallet to default to the wallet's first public account)"
                            .into(),
                    );
                }
            };
            let prof_or_default = profile.cloned().or_else(|| {
                (cli.token_program.is_none() && cli.ata_program.is_none())
                    .then(net_profile::default_profile)
            });
            let tp = resolve_token_program_for_cli(
                cli,
                prof_or_default.as_ref(),
                network_url,
                ctx,
                None,
            )?
            .ok_or("--token-program (or --profile) is required")?;
            let ata_prog =
                resolve_ata_program_for_cli(cli, prof_or_default.as_ref(), network_url, ctx)?
                    .ok_or("--ata-program (or --profile with programs.ata) is required")?;
            let (ata, seed) = vesting_sdk::lez::derive_token_account(ata_prog, tp, owner, def);
            return Ok(vec![
                format!("account {}", names::base58(&ata)),
                format!("hex {}", hex::encode(ata)),
                format!("seed {}", hex::encode(seed)),
            ]);
        }
    }
    if network_url.is_some() || cli.wallet.is_some() {
        let (Some(network), Some(wallet)) = (network_url, &cli.wallet) else {
            return Err("--network (or --profile) and --wallet must be given together".into());
        };
        let zone_id = resolve_zone_id(cli, profile, network)?;
        #[cfg(feature = "lez")]
        if let Command::Wallet { args } = &cli.command {
            std::env::set_var("LEE_WALLET_HOME_DIR", wallet);
            // `--dry-run` is also this CLI's own global flag, which clap takes before the wallet's
            // arguments: hand it on, so `vesting wallet --dry-run ...` never sends.
            let mut args = args.clone();
            if cli.dry_run && !args.iter().any(|a| a == "--dry-run") {
                args.insert(0, "--dry-run".to_string());
            }
            vesting_sdk::lez::wallet_cli(network, zone_id, args)?;
            return Ok(Vec::new());
        }
        let needs_program = !matches!(
            cli.command,
            Command::Deploy { .. }
                | Command::TokenNew { .. }
                | Command::TokenInit { .. }
                | Command::TokenAccount { .. }
                | Command::Balance { .. }
        );
        let program = match &cli.program {
            Some(account) => ctx.resolve(account)?,
            None => match default_vesting_program(profile, network) {
                Some(id) => id,
                None if !needs_program => [0u8; 32],
                None => {
                    return Err(
                        "--program <account> is required with --network (not yet set in profile)"
                            .into(),
                    );
                }
            },
        };
        refuse_new_schedules_on_legacy(cli, profile, network, &program)?;
        #[cfg(feature = "lez")]
        {
            let mut backend = LezBackend::open(
                network,
                wallet,
                program,
                cli.clock_elf.clone(),
                &cli.lez_map,
            )
            .map_err(|error| error.to_string())?;
            if let Some(zone_id) = zone_id {
                backend.set_zone_id(zone_id);
            }
            let token_program = resolve_token_program_for_cli(
                cli,
                profile,
                Some(network),
                ctx,
                (program != [0u8; 32]).then_some(&program),
            )?;
            if let Some(token_program) = token_program {
                backend.set_token_program(token_program);
            }
            let ata_program = resolve_ata_program_for_cli(cli, profile, Some(network), ctx)?;
            if let Some(ata_program) = ata_program {
                backend.set_ata_program(ata_program);
            }
            if cli.sponsor_deposit > 0 {
                backend.set_sponsor(cli.sponsor_deposit, cli.sponsor_per_claim);
            }
            backend.set_dry_run(cli.dry_run);
            backend.set_gas_limit(cli.gas_limit);
            match &cli.command {
                Command::Deploy {
                    elf,
                    payer,
                    immutable,
                } => {
                    let bytes =
                        fs::read(elf).map_err(|error| format!("{}: {}", elf.display(), error))?;
                    let (id, image) = backend
                        .deploy(&bytes, ctx.resolve(payer)?, *immutable)
                        .map_err(|error| error.to_string())?;
                    return Ok(vec![
                        format!("program {}", hex::encode(id)),
                        format!("image {}", image),
                        format!(
                            "{}",
                            if *immutable {
                                "immutable"
                            } else {
                                "updatable: the header key in this wallet can replace it"
                            }
                        ),
                    ]);
                }
                Command::TokenNew {
                    holder,
                    supply,
                    name,
                } => {
                    let program = token_program.ok_or("--token-program is required")?;
                    match backend.token_new(program, ctx.resolve(holder)?, *supply, name) {
                        Ok(definition) => {
                            return Ok(vec![format!("definition {}", hex::encode(definition))]);
                        }
                        Err(vesting_sdk::BackendError::DryRun(report)) => {
                            return Ok(dry_run_lines(report));
                        }
                        Err(error) => return Err(error.to_string()),
                    }
                }
                Command::TokenInit {
                    definition,
                    account,
                } => {
                    let program = token_program.ok_or("--token-program is required")?;
                    let (definition, account) = (ctx.resolve(definition)?, ctx.resolve(account)?);
                    match backend.token_init(program, definition, account) {
                        Ok(()) => {
                            return Ok(vec![format!(
                                "holding of {} on {}",
                                hex::encode(definition),
                                ctx.display(&account)
                            )]);
                        }
                        Err(vesting_sdk::BackendError::DryRun(report)) => {
                            return Ok(dry_run_lines(report));
                        }
                        Err(error) => return Err(error.to_string()),
                    }
                }
                Command::TokenAccount {
                    definition,
                    owner,
                    create,
                    fee_payer,
                } => {
                    let def = ctx.resolve(definition)?;
                    let owner = match owner {
                        Some(arg) => ctx.resolve_public_role(arg, "--owner")?,
                        None => backend
                            .wallet_accounts()
                            .map_err(|e| e.to_string())?
                            .into_iter()
                            .find(|(_, is_private, _)| !*is_private)
                            .map(|(id, _, _)| id)
                            .ok_or("no public account in wallet; pass --owner <account>")?,
                    };
                    let ta = backend
                        .token_account_for(owner, def)
                        .map_err(|e| e.to_string())?;
                    let mut lines = vec![
                        format!("account {}", names::base58(&ta.account)),
                        format!("hex {}", hex::encode(ta.account)),
                        format!("exists {}", ta.exists),
                        format!("balance {}", ta.balance),
                    ];
                    if *create {
                        if ta.exists {
                            lines.push("already exists".to_string());
                            return Ok(lines);
                        }
                        let payer = match fee_payer {
                            Some(arg) => ctx.resolve_public_role(arg, "--fee-payer")?,
                            None => owner,
                        };
                        let fee = backend
                            .estimate_create_token_account_fee(owner, def, payer)
                            .map_err(|e| e.to_string())?;
                        lines.push(format!(
                            "estimated fee: {} LEZ (reserves {} LEZ, payer {})",
                            fee.fee,
                            fee.needed(),
                            names::base58(&payer)
                        ));
                        if let Some(reason) = &fee.revert_reason {
                            return Err(format!(
                                "set-up simulation reverted ({reason}); refusing to send"
                            ));
                        }
                        if fee.covered() == Some(false) {
                            let have = fee.available.unwrap_or(0);
                            return Err(format!(
                                "not enough LEZ to create the fixed account: payer {} holds {} LEZ, needs {} LEZ",
                                names::base58(&payer),
                                have,
                                fee.needed()
                            ));
                        }
                        if cli.dry_run {
                            lines.push("dry run: nothing was sent".to_string());
                            return Ok(lines);
                        }
                        let created = backend
                            .create_token_account(owner, def, payer)
                            .map_err(|e| e.to_string())?;
                        lines.push(format!("created {}", names::base58(&created)));
                    }
                    return Ok(lines);
                }
                Command::Balance { account } => {
                    let (native, token) = backend
                        .balances(ctx.resolve(account)?, token_program)
                        .map_err(|error| error.to_string())?;
                    return Ok(vec![match token {
                        Some(token) => format!("native {} token {}", native, token),
                        None => format!("native {}", native),
                    }]);
                }
                Command::Address { schedule } => {
                    let address = backend
                        .address(*schedule)
                        .map_err(|error| error.to_string())?;
                    return Ok(vec![hex::encode(address)]);
                }
                Command::ShowConfig => {
                    let cfg_state = backend
                        .on_chain_config()
                        .map_err(|error| error.to_string())?;
                    return Ok(render_config_lines(
                        backend.program_id(),
                        backend.config_account(),
                        cfg_state,
                    ));
                }
                Command::InitConfig { payer, as_account } => {
                    let tp = token_program.ok_or(
                        "--token-program <id> (or a profile with programs.token) is required for init-config",
                    )?;
                    let payer = match payer {
                        Some(account) => Some(ctx.resolve(account)?),
                        None => None,
                    };
                    let as_account = match as_account {
                        Some(account) => Some(ctx.resolve(account)?),
                        None => None,
                    };
                    match backend.init_config(tp, payer, as_account) {
                        Ok(cfg) => {
                            return Ok(vec![
                                format!("config {}", hex::encode(cfg)),
                                format!("token_program {}", hex::encode(tp)),
                                format!(
                                    "canonical token program initialized to {}",
                                    names::base58(&tp)
                                ),
                            ]);
                        }
                        Err(vesting_sdk::BackendError::DryRun(report)) => {
                            return Ok(dry_run_lines(report));
                        }
                        Err(error) => return Err(error.to_string()),
                    }
                }
                _ => {}
            }
            if let Command::Import { account } = &cli.command {
                let account = ctx.resolve(account)?;
                let id = backend.import(account).map_err(|error| error.to_string())?;
                return Ok(vec![format!(
                    "imported schedule {} as {}",
                    hex::encode(account),
                    id
                )]);
            }
            // On LEZ the time comes from the chain's clock; --now applies to the JSON backend.
            let now = backend
                .try_now()
                .map_err(|error| format!("could not read the chain's clock: {error}"))?;
            if now == 0 {
                return Err("could not read the chain's clock: try again".into());
            }
            match &cli.command {
                Command::Show { schedule } => {
                    let (state, asset) = backend
                        .inspect_schedule(*schedule)
                        .map_err(|error| error.to_string())?;
                    let tp = match asset {
                        vesting_sdk::lez::program::Asset::Token { program, .. } => {
                            Some(program.into_value())
                        }
                        vesting_sdk::lez::program::Asset::Native => None,
                    };
                    return Ok(vec![render::show_with_token_program(
                        *schedule,
                        &state,
                        now,
                        tp.as_ref(),
                        |id| ctx.display(id),
                    )]);
                }
                Command::List {
                    creator,
                    beneficiary,
                } => {
                    let creator = match creator {
                        Some(arg) => Some(ctx.resolve(arg)?),
                        None => None,
                    };
                    let beneficiary = match beneficiary {
                        Some(arg) => Some(ctx.resolve(arg)?),
                        None => None,
                    };
                    backend.promote_pending();
                    let (valid, hidden) = backend.list_checked();
                    let mut lines = Vec::new();
                    for (id, state, asset) in valid {
                        if let Some(wanted) = creator {
                            if state.creator != wanted {
                                continue;
                            }
                        }
                        if let Some(wanted) = beneficiary {
                            if state.beneficiary != wanted {
                                continue;
                            }
                        }
                        let tp = match asset {
                            vesting_sdk::lez::program::Asset::Token { program, .. } => {
                                Some(program.into_value())
                            }
                            vesting_sdk::lez::program::Asset::Native => None,
                        };
                        lines.push(render::show_with_token_program(
                            id,
                            &state,
                            now,
                            tp.as_ref(),
                            |id| ctx.display(id),
                        ));
                    }
                    for (id, addr, reason) in hidden {
                        lines.push(format!(
                            "note: hid schedule {} ({}): {}",
                            id,
                            names::base58(&addr),
                            reason
                        ));
                    }
                    if lines.is_empty() {
                        lines.push("no schedules".to_string());
                    }
                    return Ok(lines);
                }
                _ => {}
            }
            run(&mut backend, cli, now, ctx)
        }
        #[cfg(not(feature = "lez"))]
        {
            let _ = (network, wallet, program, zone_id, ctx);
            Err("this CLI was built without the `lez` feature: rebuild with --features lez".into())
        }
    } else {
        let mut backend =
            JsonFileBackend::open(&cli.state, cli.now).map_err(|error| error.to_string())?;
        backend.set_dry_run(cli.dry_run);
        if cli.sponsor_deposit > 0 || cli.sponsor_per_claim > 0 {
            backend.set_sponsor(cli.sponsor_deposit, cli.sponsor_per_claim);
        }
        let now = backend.now();
        run(&mut backend, cli, now, ctx)
    }
}

fn load<B: Backend>(backend: &B, id: ScheduleId) -> Result<Schedule, String> {
    backend.load(id).map_err(|error| error.to_string())
}

fn dry_run_lines(report: String) -> Vec<String> {
    vec!["dry run (nothing was sent):".to_string(), report]
}

fn save_result<B: Backend>(
    backend: &mut B,
    caller: vesting_core::AccountId,
    id: ScheduleId,
    state: &Schedule,
    event: &Event,
) -> Result<Option<String>, String> {
    backend.set_caller(caller);
    backend
        .store(id, state)
        .map_err(|error| error.to_string())?;
    match backend.submit(event) {
        Ok(()) => Ok(None),
        Err(vesting_sdk::BackendError::DryRun(report)) => Ok(Some(report)),
        Err(error) => Err(format_backend_error(&error)),
    }
}

/// 2001-01-01 00:00:00 UTC in milliseconds. Timestamps below this almost always mean
/// Unix seconds were passed where Vest expects milliseconds (V-08).
const YEAR_2001_MS: u64 = 978_307_200_000;

/// Checks a schedule about to be created for obvious mistakes (V-08):
/// - any start/cliff/end before year 2001 when read as milliseconds (looks like Unix seconds),
/// - end already in the past (`end <= now`),
/// - more than 90% already vested at creation.
fn create_sanity_errors(state: &Schedule, now: u64) -> Vec<String> {
    let mut reasons = Vec::new();
    let check_ts = |label: &str, ts: u64, reasons: &mut Vec<String>| {
        if ts < YEAR_2001_MS {
            reasons.push(format!(
                "{label} ({ts}, {}) is before 2001 when read as milliseconds; Vest takes Unix milliseconds, not seconds",
                render::utc(ts)
            ));
        }
    };
    match &state.kind {
        ScheduleKind::Linear { start, end } => {
            check_ts("start", *start, &mut reasons);
            check_ts("end", *end, &mut reasons);
            if *end <= now {
                reasons.push(format!(
                    "end ({end}, {}) is already in the past (now is {})",
                    render::utc(*end),
                    render::utc(now)
                ));
            }
        }
        ScheduleKind::CliffLinear { start, cliff, end } => {
            check_ts("start", *start, &mut reasons);
            check_ts("cliff", *cliff, &mut reasons);
            check_ts("end", *end, &mut reasons);
            if *end <= now {
                reasons.push(format!(
                    "end ({end}, {}) is already in the past (now is {})",
                    render::utc(*end),
                    render::utc(now)
                ));
            }
        }
        ScheduleKind::Milestone { .. } => {}
    }
    let vested = state.vested_at(now);
    let ninety_pct = (state.total / 10) * 9 + ((state.total % 10) * 9) / 10;
    if vested > ninety_pct {
        let pct = vested
            .checked_mul(100)
            .map(|n| n / state.total.max(1))
            .unwrap_or_else(|| vested / (state.total / 100).max(1));
        reasons.push(format!(
            "more than 90% is already vested at creation ({vested} of {}, {pct}%)",
            state.total
        ));
    }
    reasons
}

fn check_create_sanity(state: &Schedule, now: u64, yes_really: bool) -> Result<(), String> {
    if yes_really {
        return Ok(());
    }
    let reasons = create_sanity_errors(state, now);
    if reasons.is_empty() {
        return Ok(());
    }
    let bullets = reasons
        .into_iter()
        .map(|r| format!("  - {r}"))
        .collect::<Vec<_>>()
        .join("\n");
    Err(format!(
        "refusing to create schedule:\n{bullets}\nCheck the summary above; pass --yes-really to create it anyway."
    ))
}

fn stdin_is_interactive() -> bool {
    if cfg!(test) {
        false
    } else {
        io::stdin().is_terminal()
    }
}

fn confirm_prompt() -> Result<bool, String> {
    if !stdin_is_interactive() {
        return Err("cannot prompt for confirmation without a terminal; re-run with --yes".into());
    }
    print!("Proceed? [y/N] ");
    io::stdout().flush().map_err(|error| error.to_string())?;
    let mut answer = String::new();
    match io::stdin().read_line(&mut answer) {
        Ok(0) => Ok(false),
        Ok(_) => Ok(matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "y" | "yes"
        )),
        Err(error) => Err(error.to_string()),
    }
}

fn confirm_create(
    used_lns_name: bool,
    yes: bool,
    yes_really: bool,
    interactive: bool,
    prompt: impl FnOnce() -> Result<bool, String>,
) -> Result<bool, String> {
    if yes || yes_really {
        return Ok(true);
    }
    if interactive {
        return prompt();
    }
    if used_lns_name {
        return Err(
            "refusing to create with an LNS name non-interactively without --yes; verify the resolved address above and re-run with --yes"
                .into(),
        );
    }
    Err(
        "refusing to create non-interactively without --yes; review the summary above and re-run with --yes"
            .into(),
    )
}

fn confirm_float_top_up(
    used_lns_name: bool,
    yes: bool,
    interactive: bool,
    prompt: impl FnOnce() -> Result<bool, String>,
) -> Result<bool, String> {
    if yes {
        return Ok(true);
    }
    if interactive {
        return prompt();
    }
    if used_lns_name {
        return Err(
            "refusing to top up fee float with an LNS name non-interactively without --yes; verify the resolved address, payer, and creator withdrawal terms above and re-run with --yes"
                .into(),
        );
    }
    Err(
        "refusing to top up fee float non-interactively without --yes; review the summary above (including who pays and who can withdraw the float and when) and re-run with --yes"
            .into(),
    )
}

fn confirm_disclosure(
    disclosure: &str,
    interactive: bool,
    prompt: impl FnOnce() -> Result<bool, String>,
) -> Result<bool, String> {
    println!("{}", disclosure);
    if !interactive {
        return Err(
            "refusing to submit private claim non-interactively without --yes; review the privacy disclosure above and re-run with --yes"
                .into(),
        );
    }
    prompt()
}

fn confirm(disclosure: &str) -> Result<bool, String> {
    confirm_disclosure(disclosure, stdin_is_interactive(), confirm_prompt)
}

fn claim_failure(error: VestingError) -> String {
    let mut lines = vec![render::error(&error)];
    if let VestingError::NothingClaimable { reason, .. } = &error {
        lines.push(format!("status: {}", render::waiting_reason(reason)));
    }
    lines.join("\n")
}

fn run<B: Backend>(
    backend: &mut B,
    cli: &Cli,
    now: u64,
    ctx: &mut NamesCtx,
) -> Result<Vec<String>, String> {
    match &cli.command {
        Command::Create {
            creator,
            beneficiary,
            token,
            total,
            kind,
            start,
            cliff,
            end,
            tranches,
            cancelable,
            transferable,
            cancel_authority,
            milestone_authority,
            yes,
            yes_really,
        } => {
            let schedule_kind = build_kind(*kind, *start, *cliff, *end, tranches)?;
            let params = CreateParams {
                creator: ctx.resolve_public_role(creator, "creator")?,
                beneficiary: ctx.resolve_public_role(beneficiary, "beneficiary")?,
                token: ctx.resolve(token)?,
                total: *total,
                kind: schedule_kind,
                cancelable: Some(*cancelable),
                transferable: Some(*transferable),
                cancel_authority: match cancel_authority {
                    Some(account) => Some(ctx.resolve_public_role(account, "cancel_authority")?),
                    None => None,
                },
                milestone_authority: match milestone_authority {
                    Some(account) => Some(ctx.resolve_public_role(account, "milestone_authority")?),
                    None => None,
                },
            };
            let (state, event) = create(params, now).map_err(core_error)?;
            vesting_sdk::lez::check_sink_beneficiary(
                state.beneficiary,
                None,
                &ctx.program_accounts,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                render::create_summary(&state, now, |id| ctx.display_full(id))
            );
            check_create_sanity(&state, now, *yes_really)?;
            if !cli.dry_run
                && !confirm_create(
                    ctx.has_resolved_names(),
                    *yes,
                    *yes_really,
                    stdin_is_interactive(),
                    confirm_prompt,
                )?
            {
                return Ok(vec!["cancelled: no schedule was created".to_string()]);
            }
            let id = backend.next_id();
            if let Some(report) = save_result(backend, state.creator, id, &state, &event)? {
                return Ok(dry_run_lines(report));
            }
            let state = load(backend, id).unwrap_or(state);
            Ok(vec![
                format!("created schedule {}", id),
                render::show(id, &state, now, |id| ctx.display(id)),
            ])
        }

        Command::CreateBatch {
            file,
            yes,
            yes_really,
        } => {
            let bytes = fs::read(file).map_err(|error| format!("batch file: {}", error))?;
            let items: Vec<batch::BatchParams> =
                serde_json::from_slice(&bytes).map_err(|error| format!("batch file: {}", error))?;
            let mut params = Vec::with_capacity(items.len());
            for item in items {
                params.push(item.into_params_with(&mut |text| ctx.resolve_text(text))?);
            }
            vesting_sdk::check_batch_limits(&params).map_err(|e| e.message())?;
            for item in &params {
                vesting_sdk::lez::check_sink_beneficiary(
                    item.beneficiary,
                    None,
                    &ctx.program_accounts,
                )
                .map_err(|e| e.to_string())?;
            }
            let (states, events) = create_batch(params, now).map_err(core_error)?;
            for (idx, state) in states.iter().enumerate() {
                if !*yes_really {
                    let reasons = create_sanity_errors(state, now);
                    if !reasons.is_empty() {
                        println!(
                            "Batch item {}:\n{}",
                            idx,
                            render::create_summary(state, now, |id| ctx.display_full(id))
                        );
                        let bullets = reasons
                            .into_iter()
                            .map(|r| format!("  - {r}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        return Err(format!(
                            "refusing to create batch (item {idx}):\n{bullets}\nPass --yes-really to create it anyway."
                        ));
                    }
                }
            }
            println!("Batch summary: {} schedule(s)", states.len());
            if !cli.dry_run
                && !confirm_create(
                    ctx.has_resolved_names(),
                    *yes,
                    *yes_really,
                    stdin_is_interactive(),
                    confirm_prompt,
                )?
            {
                return Ok(vec!["cancelled: no schedules were created".to_string()]);
            }
            let items: Vec<(ScheduleId, Schedule, Event)> = states
                .into_iter()
                .zip(events)
                .map(|(state, event)| (backend.next_id(), state, event))
                .collect();
            if let Some((_, first, _)) = items.first() {
                backend.set_caller(first.creator);
            }
            // One transaction on LEZ (RFP Functionality 5).
            match backend.submit_batch(&items) {
                Ok(()) => {}
                Err(vesting_sdk::BackendError::DryRun(report)) => {
                    return Ok(dry_run_lines(report));
                }
                Err(error) => return Err(format_backend_error(&error)),
            }
            Ok(items
                .iter()
                .map(|(id, _, _)| format!("created schedule {}", id))
                .collect())
        }

        Command::Claimable { schedule } => {
            let state = load(backend, *schedule)?;
            let mut lines = vec![format!(
                "claimable now: {} of {}",
                state.claimable_at(now),
                state.total
            )];
            lines.push(render::next_unlock_line(&state, now));
            Ok(lines)
        }

        Command::Summary {
            schedule,
            to,
            to_private,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.beneficiary,
            };
            let destination = match (to_private, to) {
                (Some(account), _) => AccountRef::private(ctx.resolve(account)?),
                (None, Some(account)) => {
                    AccountRef::public(ctx.resolve_public_role(account, "--to")?)
                }
                (None, None) => {
                    if state.token != [0u8; 32] {
                        if let Some(ta) = backend
                            .token_account_for(caller, state.token)
                            .map_err(|e| format!("error: {e}"))?
                        {
                            if !ta.exists {
                                let mut lines = vec![
                                    format!(
                                        "claimable now: {} of {} (to a public account)",
                                        state.claimable_at(now),
                                        state.total
                                    ),
                                    format!(
                                        "fixed token account {} does not exist yet",
                                        names::base58(&ta.account)
                                    ),
                                    format!(
                                        "set-up command: vesting token-account {} --owner {} --create",
                                        names::base58(&state.token),
                                        names::base58(&caller)
                                    ),
                                ];
                                match backend.estimate_create_token_account_fee(
                                    caller,
                                    state.token,
                                    caller,
                                ) {
                                    Ok(Some(fee)) => {
                                        if let Some(reason) = &fee.revert_reason {
                                            lines.push(format!(
                                                "the simulated set-up REVERTS: {}",
                                                reason
                                            ));
                                        } else {
                                            lines.push(format!(
                                                "estimated set-up fee: {} native LEZ, paid by the claiming public account (reserve {})",
                                                fee.fee, fee.reserve
                                            ));
                                            if let Some(have) = fee.available {
                                                let need = fee.needed();
                                                lines.push(if have >= need {
                                                    format!(
                                                        "set-up fee check: ok (the payer will have {})",
                                                        have
                                                    )
                                                } else {
                                                    format!(
                                                        "set-up fee check: NOT ENOUGH: the payer will have {}, {} short",
                                                        have,
                                                        need - have
                                                    )
                                                });
                                            }
                                        }
                                    }
                                    Ok(None) => {
                                        lines.push(
                                            "estimated set-up fee: 0 (local ledger: no fees)"
                                                .to_string(),
                                        );
                                    }
                                    Err(e) => {
                                        lines.push(format!(
                                            "estimated set-up fee: unavailable ({e})"
                                        ));
                                    }
                                }
                                lines.push(render::next_unlock_line(&state, now));
                                return Ok(lines);
                            }
                            AccountRef::public(ta.account)
                        } else {
                            AccountRef::public(caller)
                        }
                    } else {
                        AccountRef::public(caller)
                    }
                }
            };
            let summary = summary_of(backend, *schedule, caller, destination)?;
            let mut lines = vec![format!(
                "claimable now: {} of {} (to a {} account)",
                summary.claimable,
                state.total,
                if to_private.is_some() {
                    "private"
                } else {
                    "public"
                }
            )];
            lines.extend(render::fee_lines(&summary));
            lines.push(render::next_unlock_line(&state, now));
            Ok(lines)
        }

        Command::Claim {
            schedule,
            to,
            to_private,
            yes,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.beneficiary,
            };
            let (is_private, destination, public_dest_id) = match (to_private, to) {
                (Some(account), _) => {
                    // The LEZ backend asks the wallet whether this account is private; a flag
                    // cannot make an account private. This only names the destination.
                    let target = ctx.resolve(account)?;
                    // The private path's fee check (RFP Usability 4): simulate the claim first
                    // and refuse one whose fee payer could not pay its fee.
                    if state.claimable_at(now) > 0 {
                        let summary =
                            summary_of(backend, *schedule, caller, AccountRef::private(target))?;
                        for line in render::fee_lines(&summary) {
                            println!("{}", line);
                        }
                        if summary.fee.is_some() && summary.fee_covered != Some(true) {
                            return Err(
                                "error: the fee payer could not pay the claim's fee; nothing was sent"
                                    .into(),
                            );
                        }
                    }
                    backend.clear_public_claim_target();
                    backend.set_claim_target(target);
                    (true, ctx.display(&target), None)
                }
                (None, Some(account)) => {
                    let dest = ctx.resolve_public_role(account, "--to")?;
                    if dest != caller {
                        backend.set_public_claim_target(dest);
                    } else {
                        backend.clear_public_claim_target();
                    }
                    (false, ctx.display(&dest), Some(dest))
                }
                (None, None) => {
                    if state.token != [0u8; 32] {
                        if let Some(ta) = backend
                            .token_account_for(caller, state.token)
                            .map_err(|e| format!("error: {e}"))?
                        {
                            if !ta.exists && !cli.dry_run {
                                return Err(format!(
                                    "error: fixed token account {} does not exist yet; create it first with: vesting token-account {} --owner {} --create",
                                    names::base58(&ta.account),
                                    names::base58(&state.token),
                                    names::base58(&caller),
                                ));
                            }
                            if ta.account != caller {
                                backend.set_public_claim_target(ta.account);
                            } else {
                                backend.clear_public_claim_target();
                            }
                            (false, ctx.display(&ta.account), Some(ta.account))
                        } else {
                            backend.clear_public_claim_target();
                            (false, String::new(), Some(caller))
                        }
                    } else {
                        backend.clear_public_claim_target();
                        (false, String::new(), Some(caller))
                    }
                }
            };
            if is_private {
                let disclosure = render::privacy_disclosure(
                    state.claimable_at(now),
                    &ctx.display(&state.beneficiary),
                    *schedule,
                    &destination,
                );
                if !*yes && !confirm(&disclosure)? {
                    return Ok(vec!["cancelled: no claim was submitted".to_string()]);
                }
                if *yes {
                    println!("{}", disclosure);
                }
            }
            let (next, _local, event) =
                claim(&state, caller, now, is_private).map_err(claim_failure)?;
            if !is_private {
                let dest_id = public_dest_id.unwrap_or(caller);
                vesting_sdk::lez::check_sink_claim_destination(dest_id, None)
                    .map_err(|e| e.to_string())?;
                println!("claiming to public account: {}", ctx.display_full(&dest_id));
            }
            backend.set_claim_as_of(now);
            if let Some(report) = save_result(backend, caller, *schedule, &next, &event)? {
                return Ok(dry_run_lines(report));
            }
            // What the ledger (on LEZ, the chain) recorded, not the local estimate.
            let next = load(backend, *schedule)?;
            let amount = next.claimed.saturating_sub(state.claimed);
            Ok(vec![
                format!("claimed {}", amount),
                format!("claimed in total: {}", next.claimed),
                if is_private {
                    format!("destination: {} (private)", destination)
                } else if !destination.is_empty() {
                    format!("destination: {} (public)", destination)
                } else {
                    "destination: public account".to_string()
                },
            ])
        }

        Command::Cancel {
            schedule,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.cancel_authority,
            };
            let (next, _local, event) = cancel(&state, caller, now).map_err(core_error)?;
            if let Some(report) = save_result(backend, caller, *schedule, &next, &event)? {
                return Ok(dry_run_lines(report));
            }
            let next = load(backend, *schedule)?;
            let refund = next.cancelled.as_ref().map_or(0, |record| {
                state.total.saturating_sub(record.vested_at_cancel)
            });
            Ok(vec![
                format!("cancelled schedule {}", schedule),
                format!("refunded {} to the creator", refund),
                format!(
                    "{} remains claimable by the beneficiary",
                    next.claimable_at(now)
                ),
            ])
        }

        Command::MakeIrrevocable {
            schedule,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.cancel_authority,
            };
            let (next, event) = make_irrevocable(&state, caller, now).map_err(core_error)?;
            if let Some(report) = save_result(backend, caller, *schedule, &next, &event)? {
                return Ok(dry_run_lines(report));
            }
            Ok(vec![format!("schedule {} is now irrevocable", schedule)])
        }

        Command::SignalMilestone {
            schedule,
            index,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.milestone_authority,
            };
            let (next, amount, event) =
                signal_milestone(&state, caller, *index, now).map_err(core_error)?;
            if let Some(report) = save_result(backend, caller, *schedule, &next, &event)? {
                return Ok(dry_run_lines(report));
            }
            Ok(vec![format!(
                "signalled milestone {}: unlocked {}",
                index, amount
            )])
        }

        Command::Transfer {
            schedule,
            new_beneficiary,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.beneficiary,
            };
            let new_beneficiary = ctx.resolve_public_role(new_beneficiary, "new_beneficiary")?;
            vesting_sdk::lez::check_sink_beneficiary(new_beneficiary, None, &ctx.program_accounts)
                .map_err(|e| e.to_string())?;
            let (next, event) =
                transfer_beneficiary(&state, caller, new_beneficiary, now).map_err(core_error)?;
            if let Some(report) = save_result(backend, caller, *schedule, &next, &event)? {
                return Ok(dry_run_lines(report));
            }
            Ok(vec![format!(
                "beneficiary of schedule {} is now {}",
                schedule,
                ctx.display(&next.beneficiary)
            )])
        }

        Command::FloatTopUp {
            schedule,
            amount,
            payer,
            yes,
        } => {
            let state = load(backend, *schedule)?;
            let payer = ctx.resolve_public_role(payer, "--payer")?;
            if *amount == 0 {
                return Err(core_error(VestingError::ZeroFloatAmount));
            }
            if state.token == [0u8; 32] {
                return Err(core_error(VestingError::NoFloatSponsor));
            }
            if state.cancelled.is_some() {
                return Err(core_error(VestingError::FloatTopUpCancelled));
            }
            if state.claimed >= state.total {
                return Err(core_error(VestingError::FloatTopUpFullyClaimed));
            }
            if vesting_core::can_withdraw_float(&state, now) {
                return Err(core_error(VestingError::FloatTopUpAlreadyWithdrawable));
            }
            println!(
                "{}",
                render::float_top_up_summary(*schedule, &state, &payer, *amount, |id| {
                    ctx.display_full(id)
                })
            );
            if !cli.dry_run
                && !confirm_float_top_up(
                    ctx.has_resolved_names(),
                    *yes,
                    stdin_is_interactive(),
                    confirm_prompt,
                )?
            {
                return Ok(vec!["cancelled: no fee float top-up was sent".to_string()]);
            }
            match backend.top_up_float(*schedule, payer, *amount) {
                Ok(new_float) => Ok(vec![
                    format!(
                        "topped up fee float on schedule {} by {} LEZ",
                        schedule, amount
                    ),
                    format!("payer: {}", ctx.display(&payer)),
                    format!("float total: {} LEZ", new_float),
                    format!(
                        "unused float returns to creator {} ({})",
                        ctx.display_full(&state.creator),
                        render::float_withdraw_when(&state)
                    ),
                ]),
                Err(vesting_sdk::BackendError::DryRun(report)) => Ok(dry_run_lines(report)),
                Err(error) => Err(format_backend_error(&error)),
            }
        }

        Command::FloatWithdraw {
            schedule,
            as_account,
        } => {
            let state = load(backend, *schedule)?;
            let caller = match as_account {
                Some(account) => ctx.resolve_public_role(account, "--as-account")?,
                None => state.creator,
            };
            match backend.withdraw_float(*schedule, caller) {
                Ok(withdrawn) => Ok(vec![
                    format!(
                        "withdrew {} LEZ fee float from schedule {} to creator {}",
                        withdrawn,
                        schedule,
                        ctx.display(&state.creator)
                    ),
                    "float remaining: 0 LEZ".to_string(),
                ]),
                Err(vesting_sdk::BackendError::DryRun(report)) => Ok(dry_run_lines(report)),
                Err(error) => Err(format_backend_error(&error)),
            }
        }

        Command::Import { .. }
        | Command::InitConfig { .. }
        | Command::ShowConfig
        | Command::ShowTx { .. }
        | Command::ImageId { .. }
        | Command::Deploy { .. }
        | Command::Wallet { .. }
        | Command::TokenNew { .. }
        | Command::TokenInit { .. }
        | Command::TokenAccount { .. }
        | Command::Balance { .. }
        | Command::Address { .. } => {
            Err("this command needs the LEZ backend (--network, --wallet)".into())
        }

        Command::Show { schedule } => {
            let state = load(backend, *schedule)?;
            Ok(vec![render::show(*schedule, &state, now, |id| {
                ctx.display(id)
            })])
        }

        Command::List {
            creator,
            beneficiary,
        } => {
            let creator = match creator {
                Some(arg) => Some(ctx.resolve(arg)?),
                None => None,
            };
            let beneficiary = match beneficiary {
                Some(arg) => Some(ctx.resolve(arg)?),
                None => None,
            };
            let mut lines = Vec::new();
            for (id, state) in backend.list() {
                if let Some(wanted) = creator {
                    if state.creator != wanted {
                        continue;
                    }
                }
                if let Some(wanted) = beneficiary {
                    if state.beneficiary != wanted {
                        continue;
                    }
                }
                lines.push(render::show(id, &state, now, |id| ctx.display(id)));
            }
            if lines.is_empty() {
                lines.push("no schedules".to_string());
            }
            Ok(lines)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_zone_id_normalizes_trailing_slashes_against_profile_rpc() {
        let profile = NetworkProfile {
            name: "custom".into(),
            lez_version: "0.4.1".into(),
            rpc: "https://rpc.example/".into(),
            channel_id: String::new(),
            zone_id: "ab".repeat(32),
            vesting: None,
            token: None,
            ata: None,
            lns_registry: None,
            nft: None,
            vesting_floor: None,
            vesting_legacy: Vec::new(),
            source: "custom.json".into(),
        };
        let cli = Cli::parse_from(["vesting", "--network", "https://rpc.example", "list"]);
        let got = resolve_zone_id(&cli, Some(&profile), "https://rpc.example").unwrap();
        assert_eq!(got, Some([0xabu8; 32]));

        // Overriding --network to a genuinely different endpoint still drops the profile zone pin.
        let other = Cli::parse_from(["vesting", "--network", "https://other.example", "list"]);
        let dropped = resolve_zone_id(&other, Some(&profile), "https://other.example").unwrap();
        assert_eq!(dropped, None);
    }

    #[test]
    fn private_accounts_are_refused_in_schedule_roles_but_allowed_for_to_private() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let names = dir.path().join("names.json");
        let pub_a = format!("Public/{}", names::base58(&[1u8; 32]));
        let pub_b = format!("Public/{}", names::base58(&[2u8; 32]));
        let priv_p = format!("Private/{}", names::base58(&[3u8; 32]));
        let zero = hex::encode([0u8; 32]);

        // Private beneficiary in `create` is refused.
        let bad_create = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names.to_str().unwrap(),
            "--now",
            "500",
            "create",
            "--creator",
            &pub_a,
            "--beneficiary",
            &priv_p,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            "0",
            "--end",
            "1000",
        ]);
        let err = execute(&bad_create).unwrap_err();
        assert!(err.contains("private account"), "{err}");

        // Private creator in `create-batch` is refused.
        let batch_file = dir.path().join("batch.json");
        std::fs::write(
            &batch_file,
            serde_json::json!([{
                "creator": &priv_p,
                "beneficiary": &pub_b,
                "token": &zero,
                "total": "1000",
                "kind": { "type": "linear", "start": 0, "end": 1000 }
            }])
            .to_string(),
        )
        .unwrap();
        let bad_batch = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names.to_str().unwrap(),
            "--now",
            "500",
            "create-batch",
            batch_file.to_str().unwrap(),
        ]);
        let err = execute(&bad_batch).unwrap_err();
        assert!(err.contains("private account"), "{err}");

        // Public create succeeds, and Private/ destination on `claim --to-private` still works.
        let ok_create = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names.to_str().unwrap(),
            "--now",
            "500",
            "create",
            "--creator",
            &pub_a,
            "--beneficiary",
            &pub_b,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            "0",
            "--end",
            "1000",
            "--transferable",
            "true",
            "--yes-really",
        ]);
        assert!(execute(&ok_create).is_ok());

        // Transfer to a private account is refused.
        let bad_transfer = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names.to_str().unwrap(),
            "--now",
            "500",
            "transfer",
            "0",
            &priv_p,
        ]);
        let err = execute(&bad_transfer).unwrap_err();
        assert!(err.contains("private account"), "{err}");

        // Claiming to --to-private with Private/ succeeds.
        let ok_claim = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names.to_str().unwrap(),
            "--now",
            "500",
            "claim",
            "0",
            "--to-private",
            &priv_p,
            "--yes",
        ]);
        assert!(execute(&ok_claim).is_ok());
    }

    const NEW_VEST: &str = "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE";
    const OLD_VEST: &str = "H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN";
    const OFFICIAL_TOKEN: &str = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
    const OLD_TOKEN: &str = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
    const OFFICIAL_RPC: &str = "https://testnet.lez.logos.co";

    fn account(text: &str) -> vesting_core::AccountId {
        names::parse_address(text).unwrap()
    }

    #[test]
    fn the_earlier_deployment_refuses_new_schedules_and_names_the_current_program() {
        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let wallet = dir.path().join("wallet");
        let pub_a = format!("Public/{}", names::base58(&[1u8; 32]));
        let pub_b = format!("Public/{}", names::base58(&[2u8; 32]));
        let zero = hex::encode([0u8; 32]);
        let create = |program: &str, chain: [&str; 2]| {
            Cli::parse_from([
                "vesting",
                "--names",
                names_path.to_str().unwrap(),
                chain[0],
                chain[1],
                "--wallet",
                wallet.to_str().unwrap(),
                "--program",
                program,
                "create",
                "--creator",
                &pub_a,
                "--beneficiary",
                &pub_b,
                "--token",
                &zero,
                "--total",
                "1000",
                "--kind",
                "linear",
                "--start",
                "0",
                "--end",
                "1000",
            ])
        };

        // On the official testnet RPC, and with the built-in profile: refused, in a plain
        // sentence that names the program to use instead. Nothing is opened or sent.
        for chain in [["--network", OFFICIAL_RPC], ["--profile", "lez-testnet"]] {
            let err = execute(&create(OLD_VEST, chain)).unwrap_err();
            assert!(err.contains("earlier Vest deployment"), "{err}");
            assert!(err.contains("no new schedule is made there"), "{err}");
            assert!(err.contains(NEW_VEST), "{err}");
            assert!(err.contains("leaving out --program"), "{err}");
        }

        // create-batch too (refused before the file is read).
        let batch = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "--network",
            OFFICIAL_RPC,
            "--wallet",
            wallet.to_str().unwrap(),
            "--program",
            OLD_VEST,
            "create-batch",
            dir.path().join("missing.json").to_str().unwrap(),
        ]);
        let err = execute(&batch).unwrap_err();
        assert!(err.contains("earlier Vest deployment"), "{err}");

        // The current program is not refused here (it goes on to open the wallet, or says the
        // build has no `lez`).
        let err = execute(&create(NEW_VEST, ["--network", OFFICIAL_RPC])).unwrap_err();
        assert!(!err.contains("earlier Vest deployment"), "{err}");

        // Reading, claiming and cancelling on the earlier deployment are not refused.
        for command in [
            vec!["show", "0"],
            vec!["list"],
            vec!["claim", "0"],
            vec!["cancel", "0"],
        ] {
            let mut args = vec![
                "vesting",
                "--names",
                names_path.to_str().unwrap(),
                "--network",
                OFFICIAL_RPC,
                "--wallet",
                wallet.to_str().unwrap(),
                "--program",
                OLD_VEST,
            ];
            args.extend(command.iter().copied());
            let err = execute(&Cli::parse_from(args)).unwrap_err();
            assert!(
                !err.contains("earlier Vest deployment"),
                "{command:?}: {err}"
            );
        }

        // A local chain with no profile has no earlier deployments: nothing to refuse.
        let local = Cli::parse_from(["vesting", "--network", "http://127.0.0.1:18080", "list"]);
        assert!(refuse_new_schedules_on_legacy(
            &local,
            None,
            "http://127.0.0.1:18080",
            &account(OLD_VEST)
        )
        .is_ok());
    }

    #[test]
    fn the_earlier_deployment_uses_its_own_token_program() {
        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let profile = net_profile::default_profile();
        let plain = Cli::parse_from(["vesting", "--names", names_path.to_str().unwrap(), "list"]);
        let mut ctx = NamesCtx::from_cli(&plain, Some(&profile)).unwrap();
        let (old_vest, new_vest) = (account(OLD_VEST), account(NEW_VEST));

        // --program H4BEP7…: DtFUN7. The new program, or none: FWX7CE.
        let token = |cli: &Cli, ctx: &mut NamesCtx, program: Option<&vesting_core::AccountId>| {
            resolve_token_program_for_cli(cli, Some(&profile), Some(&profile.rpc), ctx, program)
        };
        assert_eq!(
            token(&plain, &mut ctx, Some(&old_vest)).unwrap(),
            Some(account(OLD_TOKEN))
        );
        assert_eq!(
            token(&plain, &mut ctx, Some(&new_vest)).unwrap(),
            Some(account(OFFICIAL_TOKEN))
        );
        assert_eq!(
            token(&plain, &mut ctx, None).unwrap(),
            Some(account(OFFICIAL_TOKEN))
        );

        // The pinned check compares against the earlier deployment's own token program.
        let with_official = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "--token-program",
            OFFICIAL_TOKEN,
            "list",
        ]);
        let err = token(&with_official, &mut ctx, Some(&old_vest)).unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");
        assert_eq!(
            token(&with_official, &mut ctx, Some(&new_vest)).unwrap(),
            Some(account(OFFICIAL_TOKEN))
        );
        let with_old = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "--token-program",
            OLD_TOKEN,
            "list",
        ]);
        assert_eq!(
            token(&with_old, &mut ctx, Some(&old_vest)).unwrap(),
            Some(account(OLD_TOKEN))
        );
        let err = token(&with_old, &mut ctx, Some(&new_vest)).unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");

        // The official RPC without --profile still knows the earlier deployment's token.
        let network_only = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "--network",
            OFFICIAL_RPC,
            "list",
        ]);
        assert_eq!(
            resolve_token_program_for_cli(
                &network_only,
                None,
                Some(OFFICIAL_RPC),
                &mut ctx,
                Some(&old_vest)
            )
            .unwrap(),
            Some(account(OLD_TOKEN))
        );
    }

    #[test]
    fn with_no_program_the_default_is_the_new_deployment() {
        let profile = net_profile::default_profile();
        assert_eq!(
            default_vesting_program(Some(&profile), OFFICIAL_RPC),
            Some(account(NEW_VEST))
        );
        // The official RPC without --profile: the built-in profile's program.
        assert_eq!(
            default_vesting_program(None, OFFICIAL_RPC),
            Some(account(NEW_VEST))
        );
        assert_eq!(
            default_vesting_program(None, "https://testnet.lez.logos.co/"),
            Some(account(NEW_VEST))
        );
        // Another chain without a profile names no program.
        assert_eq!(
            default_vesting_program(None, "http://127.0.0.1:18080"),
            None
        );
    }

    #[test]
    fn init_config_and_show_config_parse_and_respect_pinned_token_program() {
        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let tp = names::base58(&[0x55u8; 32]);
        let payer = names::base58(&[0x11u8; 32]);
        let signer = names::base58(&[0x22u8; 32]);

        // Global --token-program works cleanly with `init-config` without clap conflict.
        let parsed = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "init-config",
            "--token-program",
            &tp,
            "--payer",
            &payer,
            "--as-account",
            &signer,
        ]);
        assert_eq!(parsed.token_program.as_ref().unwrap().text(), tp);
        assert!(matches!(
            parsed.command,
            Command::InitConfig {
                payer: Some(_),
                as_account: Some(_)
            }
        ));

        let show_parsed = Cli::parse_from(["vesting", "show-config"]);
        assert!(matches!(show_parsed.command, Command::ShowConfig));

        // Pin enforcement: overriding --token-program against the built-in profile is refused.
        let profile = net_profile::default_profile();
        let mut ctx = NamesCtx::from_cli(&parsed, Some(&profile)).unwrap();
        let err = resolve_token_program_for_cli(
            &parsed,
            Some(&profile),
            Some(&profile.rpc),
            &mut ctx,
            None,
        )
        .unwrap_err();
        assert!(err.contains("cannot override --token-program"), "{err}");

        // Overriding against a local loopback RPC succeeds.
        let local_cli = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "--network",
            "http://127.0.0.1:18080",
            "--token-program",
            &tp,
            "init-config",
        ]);
        let resolved = resolve_token_program_for_cli(
            &local_cli,
            None,
            Some("http://127.0.0.1:18080"),
            &mut ctx,
            None,
        )
        .unwrap();
        assert_eq!(resolved, Some([0x55u8; 32]));
    }

    #[test]
    fn create_batch_refuses_token_batch_over_60_and_allows_60_or_61_native() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let names_path = dir.path().join("names.json");
        let creator = hex::encode([0x11u8; 32]);
        let beneficiary = hex::encode([0x22u8; 32]);
        let token = hex::encode([0x55u8; 32]);

        let write_batch = |name: &str, count: usize, tok: &str| {
            let rows: Vec<serde_json::Value> = (0..count)
                .map(|_| {
                    serde_json::json!({
                        "creator": creator,
                        "beneficiary": beneficiary,
                        "token": tok,
                        "total": "1000",
                        "kind": { "type": "linear", "start": 1000, "end": 2000 },
                        "cancelable": true,
                        "transferable": false,
                    })
                })
                .collect();
            let path = dir.path().join(name);
            fs::write(&path, serde_json::to_vec(&rows).unwrap()).unwrap();
            path
        };

        let tok_61 = write_batch("tok61.json", 61, &token);
        let cli_61 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            "1000",
            "create-batch",
            tok_61.to_str().unwrap(),
        ]);
        let err = execute(&cli_61).unwrap_err();
        assert_eq!(
            err,
            "A token batch carries at most 60 schedules (the chain fits 63). Split the batch."
        );

        let tok_60 = write_batch("tok60.json", 60, &token);
        let cli_60 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            "1000",
            "create-batch",
            tok_60.to_str().unwrap(),
            "--yes-really",
        ]);
        assert_eq!(execute(&cli_60).unwrap().len(), 60);

        let native = hex::encode([0u8; 32]);
        let nat_61 = write_batch("nat61.json", 61, &native);
        let cli_nat_61 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            "1000",
            "create-batch",
            nat_61.to_str().unwrap(),
            "--yes-really",
        ]);
        assert_eq!(execute(&cli_nat_61).unwrap().len(), 61);
    }

    #[test]
    fn cli_token_account_derives_fixed_address_and_refuses_create_without_wallet() {
        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let owner = "C9AWKV37TC5Nq9LJp961Yv31qY6qBxhyZQsbutsa7aQm";
        let def = "HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb";

        let cli = Cli::parse_from([
            "vesting",
            "--profile",
            "lez-testnet",
            "--names",
            names_path.to_str().unwrap(),
            "token-account",
            def,
            "--owner",
            owner,
        ]);
        let lines = execute(&cli).unwrap();
        let prof = net_profile::default_profile();
        let (expected_ata, expected_seed) = vesting_sdk::lez::derive_token_account(
            prof.ata.unwrap(),
            prof.token.unwrap(),
            names::parse_address(owner).unwrap(),
            names::parse_address(def).unwrap(),
        );
        assert_eq!(
            lines[0],
            format!("account {}", names::base58(&expected_ata))
        );
        assert_eq!(lines[1], format!("hex {}", hex::encode(expected_ata)));
        assert_eq!(lines[2], format!("seed {}", hex::encode(expected_seed)));

        // `--create` without `--wallet` fails clearly.
        let cli_create = Cli::parse_from([
            "vesting",
            "--profile",
            "lez-testnet",
            "--names",
            names_path.to_str().unwrap(),
            "token-account",
            def,
            "--owner",
            owner,
            "--create",
        ]);
        let err = execute(&cli_create).unwrap_err();
        assert!(err.contains("--wallet"), "{err}");
    }

    #[test]
    fn cli_claim_to_and_default_token_claim_route_to_token_account_for() {
        use vesting_sdk::{BackendError, ScheduleId, TokenAccount};

        struct CliAtaBackend {
            inner: JsonFileBackend,
            ata: [u8; 32],
            ata_exists: bool,
            last_public_target: Option<[u8; 32]>,
            queued_public_target: Option<[u8; 32]>,
        }
        impl Backend for CliAtaBackend {
            fn now(&self) -> u64 {
                self.inner.now()
            }
            fn load(&self, id: ScheduleId) -> Result<vesting_core::Schedule, BackendError> {
                self.inner.load(id)
            }
            fn store(
                &mut self,
                id: ScheduleId,
                schedule: &vesting_core::Schedule,
            ) -> Result<(), BackendError> {
                self.inner.store(id, schedule)
            }
            fn next_id(&mut self) -> ScheduleId {
                self.inner.next_id()
            }
            fn list(&self) -> Vec<(ScheduleId, vesting_core::Schedule)> {
                self.inner.list()
            }
            fn set_public_claim_target(&mut self, target: [u8; 32]) {
                self.queued_public_target = Some(target);
            }
            fn clear_public_claim_target(&mut self) {
                self.queued_public_target = None;
            }
            fn submit(&mut self, event: &vesting_core::Event) -> Result<(), BackendError> {
                self.last_public_target = self.queued_public_target.take();
                self.inner.submit(event)
            }
            fn token_account_for(
                &self,
                _owner: [u8; 32],
                _definition: [u8; 32],
            ) -> Result<Option<TokenAccount>, BackendError> {
                Ok(Some(TokenAccount {
                    account: self.ata,
                    exists: self.ata_exists,
                    balance: 0,
                    is_ata: true,
                }))
            }
            fn estimate_create_token_account_fee(
                &mut self,
                _owner: [u8; 32],
                _definition: [u8; 32],
                _fee_payer: [u8; 32],
            ) -> Result<Option<vesting_sdk::FeeEstimate>, BackendError> {
                Ok(Some(vesting_sdk::FeeEstimate {
                    fee: 470_960,
                    reserve: 588_700,
                    payer: vesting_sdk::FeePayer::Caller,
                    available: Some(10_000_000),
                    revert_reason: None,
                }))
            }
            fn estimate_fee(
                &mut self,
                _id: ScheduleId,
                _state: &vesting_core::Schedule,
                _event: &vesting_core::Event,
            ) -> Result<Option<vesting_sdk::FeeEstimate>, BackendError> {
                if !self.ata_exists && self.queued_public_target == Some(self.ata) {
                    return Ok(Some(vesting_sdk::FeeEstimate {
                        fee: 80_006_192,
                        reserve: 80_006_192,
                        payer: vesting_sdk::FeePayer::Caller,
                        available: Some(100_000_000),
                        revert_reason: Some("missing target holding".into()),
                    }));
                }
                Ok(Some(vesting_sdk::FeeEstimate {
                    fee: 770_480,
                    reserve: 963_100,
                    payer: vesting_sdk::FeePayer::Caller,
                    available: Some(10_000_000),
                    revert_reason: None,
                }))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let state_path = dir.path().join("state.json");
        let names_path = dir.path().join("names.json");
        let creator = [0x11u8; 32];
        let ben = [0x22u8; 32];
        let tok = [0x55u8; 32];
        let ata = [0x77u8; 32];
        let explicit_to = [0x88u8; 32];

        let mut backend = CliAtaBackend {
            inner: JsonFileBackend::open(&state_path, Some(1_500)).unwrap(),
            ata,
            ata_exists: false,
            last_public_target: None,
            queued_public_target: None,
        };
        let (sched, ev) = vesting_core::create(
            CreateParams {
                creator,
                beneficiary: ben,
                token: tok,
                total: 1_000,
                kind: ScheduleKind::Linear {
                    start: 1_000,
                    end: 2_000,
                },
                cancelable: Some(true),
                transferable: Some(false),
                cancel_authority: None,
                milestone_authority: None,
            },
            1_000,
        )
        .unwrap();
        let id = backend.next_id();
        backend.store(id, &sched).unwrap();
        backend.submit(&ev).unwrap();

        let cli_default = Cli::parse_from([
            "vesting",
            "--state",
            state_path.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            "1500",
            "claim",
            "0",
        ]);
        let mut ctx = NamesCtx::from_cli(&cli_default, None).unwrap();

        // 0. Summary when fixed token account does not exist yet: never prints a reverting fee
        //    (80,006,192); instead says the fixed account does not exist and prints the set-up
        //    command and its fee (470,960).
        let cli_summary = Cli::parse_from([
            "vesting",
            "--state",
            state_path.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            "1500",
            "summary",
            "0",
        ]);
        let sum_missing = run(&mut backend, &cli_summary, 1_500, &mut ctx).unwrap();
        let sum_missing_text = sum_missing.join("\n");
        assert!(
            sum_missing_text.contains("does not exist yet")
                && sum_missing_text.contains("vesting token-account")
                && sum_missing_text.contains("--create")
                && sum_missing_text.contains("470960"),
            "{sum_missing_text}"
        );
        assert!(
            !sum_missing_text.contains("80006192") && !sum_missing_text.contains("REVERTS"),
            "{sum_missing_text}"
        );

        // 1. Default token claim refuses clearly when fixed account does not exist yet.
        let err = run(&mut backend, &cli_default, 1_500, &mut ctx).unwrap_err();
        assert!(
            err.contains("token-account") && err.contains("--create"),
            "{err}"
        );

        // 2. Once token account exists, summary estimates the real claim fee (770,480) and
        //    default token claim routes to `token_account_for`.
        backend.ata_exists = true;
        let sum_ready = run(&mut backend, &cli_summary, 1_500, &mut ctx).unwrap();
        let sum_ready_text = sum_ready.join("\n");
        assert!(
            sum_ready_text.contains("770480") && !sum_ready_text.contains("REVERTS"),
            "{sum_ready_text}"
        );
        let out = run(&mut backend, &cli_default, 1_500, &mut ctx).unwrap();
        assert_eq!(backend.last_public_target, Some(ata));
        assert!(
            out.iter()
                .any(|l| l.contains(&hex::encode(ata)) || l.contains(&names::base58(&ata))),
            "{out:?}"
        );

        // 3. Explicit `--to <public account>` overrides the destination.
        let cli_to = Cli::parse_from([
            "vesting",
            "--state",
            state_path.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            "2000",
            "claim",
            "0",
            "--to",
            &names::base58(&explicit_to),
        ]);
        let out = run(&mut backend, &cli_to, 2_000, &mut ctx).unwrap();
        assert_eq!(backend.last_public_target, Some(explicit_to));
        assert!(out.iter().any(|l| l.contains("(public)")), "{out:?}");
    }

    fn read_full_http_request(stream: &mut std::net::TcpStream) -> String {
        use std::io::Read;

        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            buf.extend_from_slice(&chunk[..n]);
            if header_end.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let headers = String::from_utf8_lossy(&buf[..pos]);
                    for line in headers.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if buf.len() >= end + content_len {
                    break;
                }
            }
        }
        let end = header_end.unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[end..]).to_string()
    }

    #[test]
    fn show_tx_and_not_confirmed_exit_code_2() {
        use std::io::Write;
        use std::net::{Shutdown, TcpListener};

        let msg = vesting_sdk::BackendError::NotConfirmed {
            hash: "deadbeef".into(),
        }
        .to_string();
        assert_eq!(
            msg,
            "not confirmed yet: transaction deadbeef; check again with `vesting show-tx deadbeef`"
        );
        assert_eq!(exit_code_for_error(&msg), 2);
        assert_eq!(exit_code_for_error("error: something else"), 1);

        // Spin up a tiny one-shot mock JSON-RPC server for two `show-tx` calls:
        // first null (unconfirmed -> exit 2), second [tx, 16311] + tip 16320 (included -> exit 0).
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let responses = [
                r#"{"jsonrpc":"2.0","id":1,"result":null}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":[{"Public":{}},16311]}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":16320}"#,
            ];
            for body in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = read_full_http_request(&mut stream);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(reply.as_bytes()).unwrap();
                let _ = stream.flush();
                let _ = stream.shutdown(Shutdown::Write);
            }
        });

        let url = format!("http://{addr}");
        // Its own names file: the shared default one may be mid-write by another test.
        let names_dir = tempfile::tempdir().unwrap();
        let names_path = names_dir.path().join("names.json");
        let names_arg = names_path.to_str().unwrap();
        let cli_missing = Cli::parse_from([
            "vesting",
            "--names",
            names_arg,
            "--network",
            &url,
            "show-tx",
            "abc123",
        ]);
        let err = execute(&cli_missing).unwrap_err();
        assert_eq!(exit_code_for_error(&err), 2);
        assert!(
            err.contains("not confirmed yet: transaction abc123"),
            "{err}"
        );

        let cli_found = Cli::parse_from([
            "vesting",
            "--names",
            names_arg,
            "--network",
            &url,
            "show-tx",
            "abc123",
        ]);
        let lines = execute(&cli_found).unwrap();
        let text = lines.join("\n");
        assert!(
            text.contains("transaction abc123") && text.contains("block 16311"),
            "{text}"
        );
        server.join().unwrap();
    }

    #[test]
    fn show_tx_says_not_final_yet_until_6_blocks_deep() {
        use std::io::Write;
        use std::net::{Shutdown, TcpListener};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // 3 `show-tx` calls (each makes getTransaction + getLastBlockId):
            // 1) block 16812, tip 16812 (0 deep -> not final yet)
            // 2) block 16812, tip 16817 (5 deep -> not final yet)
            // 3) block 16812, tip 16818 (6 deep -> final)
            let responses = [
                r#"{"jsonrpc":"2.0","id":1,"result":[{"Public":{}},16812]}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":16812}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":[{"Public":{}},16812]}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":16817}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":[{"Public":{}},16812]}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":16818}"#,
            ];
            for body in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = read_full_http_request(&mut stream);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(reply.as_bytes()).unwrap();
                let _ = stream.flush();
                let _ = stream.shutdown(Shutdown::Write);
            }
        });

        let url = format!("http://{addr}");
        // Its own names file: the shared default one may be mid-write by another test.
        let names_dir = tempfile::tempdir().unwrap();
        let names_path = names_dir.path().join("names.json");
        let cli = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "--network",
            &url,
            "show-tx",
            "abc123",
        ]);

        let out_0 = execute(&cli).unwrap().join("\n");
        assert!(
            out_0.contains("included in block 16812 (not final yet)"),
            "expected not final yet at depth 0: {out_0}"
        );

        let out_5 = execute(&cli).unwrap().join("\n");
        assert!(
            out_5.contains("included in block 16812 (not final yet)"),
            "expected not final yet at depth 5: {out_5}"
        );

        let out_6 = execute(&cli).unwrap().join("\n");
        assert!(
            !out_6.contains("(not final yet)") && out_6.contains("block 16812"),
            "expected final at depth 6: {out_6}"
        );
        server.join().unwrap();
    }

    #[test]
    fn dry_run_create_prints_normal_report_and_returns_ok() {
        use vesting_sdk::BackendError;

        struct DryRunBackend;
        impl Backend for DryRunBackend {
            fn now(&self) -> u64 {
                1_000
            }
            fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
                Err(BackendError::NotFound(id))
            }
            fn store(&mut self, _id: ScheduleId, _schedule: &Schedule) -> Result<(), BackendError> {
                Ok(())
            }
            fn next_id(&mut self) -> ScheduleId {
                0
            }
            fn list(&self) -> Vec<(ScheduleId, Schedule)> {
                Vec::new()
            }
            fn submit(&mut self, _event: &Event) -> Result<(), BackendError> {
                Err(BackendError::DryRun(
                    "cycles: 61500\nbytes: 680\nfee: 497440".into(),
                ))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let creator = names::base58(&[0x11u8; 32]);
        let beneficiary = names::base58(&[0x22u8; 32]);
        let cli = Cli::parse_from([
            "vesting",
            "--dry-run",
            "--names",
            names_path.to_str().unwrap(),
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &hex::encode([0u8; 32]),
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            "0",
            "--end",
            "2000",
            "--yes-really",
        ]);
        let mut ctx = NamesCtx::from_cli(&cli, None).unwrap();
        let mut backend = DryRunBackend;
        let lines = run(&mut backend, &cli, 1_000, &mut ctx)
            .expect("--dry-run create must succeed with exit 0");
        let joined = lines.join("\n");
        assert!(joined.contains("dry run (nothing was sent):"), "{joined}");
        assert!(joined.contains("cycles: 61500"), "{joined}");
        assert!(
            !joined.to_ascii_lowercase().contains("backend i/o error"),
            "{joined}"
        );
    }

    #[test]
    fn dry_run_batch_flags_fee_reserve_shortfall_instead_of_saying_applies() {
        use vesting_sdk::{BackendError, FeeEstimate, FeePayer};

        struct ReserveShortDryRunBackend;
        impl Backend for ReserveShortDryRunBackend {
            fn now(&self) -> u64 {
                1_000
            }
            fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
                Err(BackendError::NotFound(id))
            }
            fn store(&mut self, _id: ScheduleId, _schedule: &Schedule) -> Result<(), BackendError> {
                Ok(())
            }
            fn next_id(&mut self) -> ScheduleId {
                0
            }
            fn list(&self) -> Vec<(ScheduleId, Schedule)> {
                Vec::new()
            }
            fn submit(&mut self, _event: &Event) -> Result<(), BackendError> {
                unreachable!()
            }
            fn submit_batch(
                &mut self,
                _items: &[(ScheduleId, Schedule, Event)],
            ) -> Result<(), BackendError> {
                let raw = "metered cycles: 5699894\nfee at head: 45780760\nreserve at head: 57180552\naction: applies";
                let est = FeeEstimate {
                    fee: 45_780_760,
                    reserve: 57_180_552,
                    payer: FeePayer::Caller,
                    available: Some(46_642_631),
                    revert_reason: None,
                };
                Err(BackendError::DryRun(
                    vesting_sdk::lez::annotate_dry_run_report(raw, &est),
                ))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let batch_path = dir.path().join("batch.json");
        let creator = hex::encode([0x11u8; 32]);
        let beneficiary = hex::encode([0x22u8; 32]);
        let native = hex::encode([0u8; 32]);
        fs::write(
            &batch_path,
            serde_json::json!([{
                "creator": creator,
                "beneficiary": beneficiary,
                "token": native,
                "total": "100",
                "kind": { "type": "linear", "start": 0, "end": 2000 },
            }])
            .to_string(),
        )
        .unwrap();

        let cli = Cli::parse_from([
            "vesting",
            "--dry-run",
            "--names",
            names_path.to_str().unwrap(),
            "create-batch",
            batch_path.to_str().unwrap(),
            "--yes-really",
        ]);
        let mut ctx = NamesCtx::from_cli(&cli, None).unwrap();
        let mut backend = ReserveShortDryRunBackend;
        let lines = run(&mut backend, &cli, 1_000, &mut ctx).unwrap();
        let joined = lines.join("\n");
        assert!(
            !joined.contains("action: applies"),
            "CLI dry run must not say applies when reserve is short:\n{joined}"
        );
        assert!(joined.contains("10537921 LEZ short"), "{joined}");
        assert!(joined.contains("fee reserve"), "{joined}");
    }

    #[test]
    fn create_for_existing_on_chain_schedule_refuses_with_import_hint_and_refusal_exit_code() {
        use vesting_sdk::BackendError;

        const EXISTING: &str = "9HVNt1zShUwxMutJArTowr2d9Z1NLrfJmsjLD9v9g62q";

        struct AlreadyExistsBackend;
        impl Backend for AlreadyExistsBackend {
            fn now(&self) -> u64 {
                1_000
            }
            fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
                Err(BackendError::NotFound(id))
            }
            fn store(&mut self, _id: ScheduleId, _schedule: &Schedule) -> Result<(), BackendError> {
                Ok(())
            }
            fn next_id(&mut self) -> ScheduleId {
                0
            }
            fn list(&self) -> Vec<(ScheduleId, Schedule)> {
                Vec::new()
            }
            fn submit(&mut self, _event: &Event) -> Result<(), BackendError> {
                Err(BackendError::AlreadyExists {
                    address: EXISTING.into(),
                })
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let creator = names::base58(&[0x11u8; 32]);
        let beneficiary = names::base58(&[0x22u8; 32]);
        let cli = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &hex::encode([0u8; 32]),
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            "0",
            "--end",
            "2000",
            "--yes-really",
        ]);
        let mut ctx = NamesCtx::from_cli(&cli, None).unwrap();
        let mut backend = AlreadyExistsBackend;
        let err = run(&mut backend, &cli, 1_000, &mut ctx).unwrap_err();
        assert_eq!(
            err,
            format!(
                "That schedule already exists on the chain (an earlier send landed). Run `vesting import {EXISTING}` to add it to your list."
            )
        );
        assert_eq!(exit_code_for_error(&err), 1);
    }

    #[test]
    fn create_timeout_prints_tx_id_and_show_tx_hint_and_pending_schedule_is_listed_once_on_chain() {
        use vesting_sdk::BackendError;

        const TX_ID: &str = "de0fdd4937709cdaf7d077fedee4a40dd87538f5e3c9768ef94666d18a6a20ce";

        struct TimeoutThenLandBackend {
            tracker: vesting_sdk::lez::PendingScheduleTracker,
            stored: Option<(ScheduleId, Schedule)>,
            schedules_on_chain: std::collections::BTreeMap<String, Schedule>,
            landed: bool,
        }
        impl Backend for TimeoutThenLandBackend {
            fn now(&self) -> u64 {
                1_000
            }
            fn load(&self, id: ScheduleId) -> Result<Schedule, BackendError> {
                let addr = self
                    .tracker
                    .ids
                    .get(&id)
                    .or_else(|| self.tracker.pending.get(&id))
                    .ok_or(BackendError::NotFound(id))?;
                if !self.landed {
                    return Err(BackendError::NotFound(id));
                }
                self.schedules_on_chain
                    .get(addr)
                    .cloned()
                    .ok_or(BackendError::NotFound(id))
            }
            fn store(&mut self, id: ScheduleId, schedule: &Schedule) -> Result<(), BackendError> {
                self.stored = Some((id, schedule.clone()));
                Ok(())
            }
            fn next_id(&mut self) -> ScheduleId {
                let id = self.tracker.next;
                self.tracker.next += 1;
                id
            }
            fn list(&self) -> Vec<(ScheduleId, Schedule)> {
                let mut ids: Vec<ScheduleId> = self.tracker.ids.keys().copied().collect();
                for &id in self.tracker.pending.keys() {
                    if !self.tracker.ids.contains_key(&id) {
                        ids.push(id);
                    }
                }
                ids.sort_unstable();
                ids.into_iter()
                    .filter_map(|id| self.load(id).ok().map(|s| (id, s)))
                    .collect()
            }
            fn submit(&mut self, _event: &Event) -> Result<(), BackendError> {
                let (id, state) = self.stored.take().unwrap();
                let addr_hex = hex::encode([0x42u8; 32]);
                self.schedules_on_chain.insert(addr_hex.clone(), state);
                self.tracker.record_pending(&[(id, addr_hex)]);
                Err(BackendError::Io(format!(
                    "{TX_ID} not included: Transaction not found in preconfigured amount of blocks"
                )))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let names_path = dir.path().join("names.json");
        let creator = names::base58(&[0x11u8; 32]);
        let beneficiary = names::base58(&[0x22u8; 32]);
        let create_cli = Cli::parse_from([
            "vesting",
            "--names",
            names_path.to_str().unwrap(),
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &hex::encode([0u8; 32]),
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            "0",
            "--end",
            "2000",
            "--yes-really",
        ]);
        let mut ctx = NamesCtx::from_cli(&create_cli, None).unwrap();
        let mut backend = TimeoutThenLandBackend {
            tracker: Default::default(),
            stored: None,
            schedules_on_chain: Default::default(),
            landed: false,
        };
        let err = run(&mut backend, &create_cli, 1_000, &mut ctx).unwrap_err();
        assert!(
            err.contains("not included: Transaction not found in preconfigured amount of blocks"),
            "{err}"
        );
        assert!(err.contains(TX_ID), "{err}");
        assert!(
            err.contains(&format!(
                "It may still be included. Check with `vesting show-tx {TX_ID}` before sending again."
            )),
            "{err}"
        );
        assert_eq!(exit_code_for_error(&err), 2);

        // Before the transaction lands, `list` shows no schedules.
        let list_cli =
            Cli::parse_from(["vesting", "--names", names_path.to_str().unwrap(), "list"]);
        let before = run(&mut backend, &list_cli, 1_000, &mut ctx).unwrap();
        assert_eq!(before, vec!["no schedules".to_string()]);

        // Once the transaction lands on chain, `list` picks up the pending schedule id 0.
        backend.landed = true;
        let after = run(&mut backend, &list_cli, 1_000, &mut ctx).unwrap();
        assert!(
            after.iter().any(|l| l.contains("schedule 0")),
            "expected pending schedule 0 to appear in list once on chain: {after:?}"
        );
    }

    #[test]
    fn v08_create_sanity_refuses_seconds_past_end_and_over_90_percent_with_yes_really_override() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let names_path = dir.path().join("names.json");
        let creator = names::base58(&[0x11u8; 32]);
        let beneficiary = names::base58(&[0x22u8; 32]);
        let zero = hex::encode([0u8; 32]);
        // Real millisecond clock: 2026-12-14 00:00:00 UTC.
        let now_ms: u64 = 1_797_206_400_000;
        let now_str = now_ms.to_string();

        // 1. Unix seconds passed where ms expected (before year 2001 when read as ms).
        let sec_start = (now_ms / 1_000).to_string();
        let sec_end = (now_ms / 1_000 + 86_400).to_string();
        let bad_secs = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &sec_start,
            "--end",
            &sec_end,
        ]);
        let err = execute(&bad_secs).unwrap_err();
        assert!(err.contains("before 2001"), "{err}");
        assert!(err.contains("milliseconds"), "{err}");
        assert!(err.contains("--yes-really"), "{err}");

        // 2. End already in the past (real ms, but end < now).
        let past_start = (now_ms - 200_000).to_string();
        let past_end = (now_ms - 100_000).to_string();
        let bad_past = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &past_start,
            "--end",
            &past_end,
        ]);
        let err = execute(&bad_past).unwrap_err();
        assert!(err.contains("already in the past"), "{err}");
        assert!(err.contains("--yes-really"), "{err}");

        // 3. More than 90% vested at creation (95% vested), refused without --yes-really.
        let s95 = (now_ms - 95_000).to_string();
        let e95 = (now_ms + 5_000).to_string();
        let bad_95 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &s95,
            "--end",
            &e95,
        ]);
        let err = execute(&bad_95).unwrap_err();
        assert!(err.contains("more than 90%"), "{err}");
        assert!(err.contains("--yes-really"), "{err}");

        // `--yes` alone must NOT override the sanity refusal.
        let bad_95_yes = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &s95,
            "--end",
            &e95,
            "--yes",
        ]);
        assert!(execute(&bad_95_yes).is_err());

        // `--yes-really` overrides the refusal and creates the schedule.
        let ok_95 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &s95,
            "--end",
            &e95,
            "--yes-really",
        ]);
        assert!(execute(&ok_95).is_ok());

        // 4. Exactly 90% vested and future end in ms: refused non-interactively without --yes,
        // succeeds with --yes (without needing --yes-really).
        let s90 = (now_ms - 90_000).to_string();
        let e90 = (now_ms + 10_000).to_string();
        let no_yes_90 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &s90,
            "--end",
            &e90,
        ]);
        let err = execute(&no_yes_90).unwrap_err();
        assert!(err.contains("--yes"), "{err}");

        let ok_90 = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &beneficiary,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &s90,
            "--end",
            &e90,
            "--yes",
        ]);
        assert!(execute(&ok_90).is_ok());
    }

    #[test]
    fn v08_create_lns_name_requires_yes_non_interactively_and_interactive_prompt_works() {
        use std::sync::Arc;

        // Interactive terminal: asks y/N unless --yes or --yes-really is passed.
        assert!(!confirm_create(false, false, false, true, || Ok(false)).unwrap());
        assert!(confirm_create(false, false, false, true, || Ok(true)).unwrap());
        assert!(confirm_create(true, false, false, true, || Ok(true)).unwrap());
        assert!(!confirm_create(true, false, false, true, || Ok(false)).unwrap());
        assert!(confirm_create(true, true, false, true, || panic!("must not prompt")).unwrap());
        // Non-interactive without --yes: refused immediately for both LNS names and raw addresses.
        let err = confirm_create(true, false, false, false, || panic!("no tty")).unwrap_err();
        assert!(err.contains("--yes"), "{err}");
        assert!(confirm_create(true, true, false, false, || panic!("no tty")).unwrap());
        let err_raw = confirm_create(false, false, false, false, || panic!("no tty")).unwrap_err();
        assert!(err_raw.contains("--yes"), "{err_raw}");
        assert!(confirm_create(false, true, false, false, || panic!("no tty")).unwrap());
        // Private claim disclosure confirmation: refuses immediately when non-interactive.
        let err_priv = confirm_disclosure("disclosure", false, || panic!("no tty")).unwrap_err();
        assert!(err_priv.contains("--yes"), "{err_priv}");
        assert!(!confirm_disclosure("disclosure", true, || Ok(false)).unwrap());
        assert!(confirm_disclosure("disclosure", true, || Ok(true)).unwrap());

        // Full Command::Create with an LNS name resolved via MockRpc:
        let dir = tempfile::tempdir().unwrap();
        let state_path = dir.path().join("state.json");
        let names_path = dir.path().join("names.json");
        let lns_id = [0x77u8; 32];
        let alice_id = [0x22u8; 32];
        let creator = names::base58(&[0x11u8; 32]);
        let zero = hex::encode([0u8; 32]);
        let now_ms: u64 = 1_797_206_400_000;
        let start = now_ms.to_string();
        let end = (now_ms + 86_400_000).to_string();

        let mock_ctx = |rpc: Arc<names::MockRpc>| NamesCtx {
            client: Some(Client::new(rpc)),
            lns: Some(lns_id),
            book: NameBook::default(),
            path: names_path.clone(),
            now: now_ms,
            resolved_names: Vec::new(),
            program_accounts: Vec::new(),
        };

        // Without --yes: refused in non-interactive run, and resolved name recorded.
        let rpc1 = Arc::new(names::MockRpc::new());
        rpc1.push_ok(
            "getAccountView",
            names::mock_record_answer(&lns_id, "alice", &alice_id, u64::MAX),
        );
        let mut ctx1 = mock_ctx(rpc1);
        let mut backend = JsonFileBackend::open(&state_path, Some(now_ms)).unwrap();
        let cli_no_yes = Cli::parse_from([
            "vesting",
            "--state",
            state_path.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            "alice",
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &start,
            "--end",
            &end,
        ]);
        let err = run(&mut backend, &cli_no_yes, now_ms, &mut ctx1).unwrap_err();
        assert!(err.contains("LNS name") && err.contains("--yes"), "{err}");
        assert_eq!(ctx1.resolved_names, vec![("alice".to_string(), alice_id)]);
        assert!(backend.list().is_empty(), "must not create when refused");

        // With --yes: succeeds.
        let rpc2 = Arc::new(names::MockRpc::new());
        rpc2.push_ok(
            "getAccountView",
            names::mock_record_answer(&lns_id, "alice", &alice_id, u64::MAX),
        );
        let mut ctx2 = mock_ctx(rpc2);
        let cli_yes = Cli::parse_from([
            "vesting",
            "--state",
            state_path.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            "alice",
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &start,
            "--end",
            &end,
            "--yes",
        ]);
        let out = run(&mut backend, &cli_yes, now_ms, &mut ctx2).unwrap();
        assert!(out[0].contains("created schedule 0"), "{out:?}");
    }

    #[test]
    fn v05_cli_refuses_zero_and_program_account_beneficiaries() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let names_path = dir.path().join("names.json");
        let creator = names::base58(&[0x11u8; 32]);
        let zero = hex::encode([0u8; 32]);
        let now_ms: u64 = 1_797_206_400_000;
        let now_str = now_ms.to_string();
        let start = now_ms.to_string();
        let end = (now_ms + 86_400_000).to_string();

        // Zero beneficiary refused.
        let bad_zero = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &zero,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &start,
            "--end",
            &end,
        ]);
        let err = execute(&bad_zero).unwrap_err();
        assert!(err.contains("zero address"), "{err}");

        // Beneficiary equal to `--program` account refused.
        let bad_prog = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "--program",
            NEW_VEST,
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            NEW_VEST,
            "--token",
            &zero,
            "--total",
            "1000",
            "--kind",
            "linear",
            "--start",
            &start,
            "--end",
            &end,
        ]);
        let err = execute(&bad_prog).unwrap_err();
        assert!(err.contains("program's own accounts"), "{err}");
    }

    #[test]
    fn cli_float_top_up_and_float_withdraw_with_dry_run_support() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let names_path = dir.path().join("names.json");
        let creator = names::base58(&[0x11u8; 32]);
        let bene = names::base58(&[0x22u8; 32]);
        let payer = names::base58(&[0x33u8; 32]);
        let token = names::base58(&[0x44u8; 32]);
        let now_ms: u64 = 1_797_206_400_000;
        let now_str = now_ms.to_string();
        let start = now_ms.to_string();
        let end_ms = now_ms + 86_400_000;
        let end = end_ms.to_string();

        // Create a sponsored token schedule (deposit 1000, per_claim 300).
        let create_cmd = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "--sponsor-deposit",
            "1000",
            "--sponsor-per-claim",
            "300",
            "create",
            "--creator",
            &creator,
            "--beneficiary",
            &bene,
            "--token",
            &token,
            "--total",
            "10000",
            "--kind",
            "linear",
            "--start",
            &start,
            "--end",
            &end,
            "--yes",
        ]);
        let out = execute(&create_cmd).unwrap();
        assert!(out[0].contains("created schedule 0"), "{out:?}");

        // P-03: omitting --payer is rejected by CLI argument parser (never defaults silently to creator).
        let missing_payer = Cli::try_parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "float-top-up",
            "0",
            "500",
            "--yes",
        ]);
        assert!(
            missing_payer.is_err(),
            "float-top-up must require --payer explicitly"
        );

        // P-03: non-interactive float-top-up without --yes is refused after printing summary.
        let no_yes = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "float-top-up",
            "0",
            "500",
            "--payer",
            &payer,
        ]);
        let err = execute(&no_yes).unwrap_err();
        assert!(err.contains("--yes"), "{err}");

        // Summary text names the payer, non-refundability, creator, and withdrawal timing.
        let loaded = JsonFileBackend::open(&state, Some(now_ms))
            .unwrap()
            .load(0)
            .unwrap();
        let summary = render::float_top_up_summary(0, &loaded, &[0x33u8; 32], 500, names::base58);
        assert!(summary.contains(&payer), "{summary}");
        assert!(summary.contains(&creator), "{summary}");
        assert!(summary.contains("Not refundable to the payer"), "{summary}");
        assert!(summary.contains("365 days after end"), "{summary}");

        // Dry run of float-top-up succeeds without --yes and does not mutate float.
        let dry_top_up = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "--dry-run",
            "float-top-up",
            "0",
            "500",
            "--payer",
            &payer,
        ]);
        let out = execute(&dry_top_up).unwrap();
        assert!(out[0].contains("dry run"), "{out:?}");
        assert!(out[1].contains("float 1500"), "{out:?}");

        // Real float-top-up by third-party payer with --yes increases float from 1000 -> 1500.
        let real_top_up = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "float-top-up",
            "0",
            "500",
            "--payer",
            &payer,
            "--yes",
        ]);
        let out = execute(&real_top_up).unwrap();
        assert!(out[0].contains("topped up fee float"), "{out:?}");
        assert!(out[2].contains("1500 LEZ"), "{out:?}");
        assert!(out[3].contains(&creator), "{out:?}");

        // Zero amount top-up is refused (code 26).
        let zero_top_up = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "float-top-up",
            "0",
            "0",
            "--payer",
            &payer,
            "--yes",
        ]);
        let err = execute(&zero_top_up).unwrap_err();
        assert!(err.contains("code 26"), "{err}");

        // P-02: dust top-up below per_claim (300) is refused (code 33).
        let dust_top_up = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "float-top-up",
            "0",
            "100",
            "--payer",
            &payer,
            "--yes",
        ]);
        let err = execute(&dust_top_up).unwrap_err();
        assert!(err.contains("vesting error 33"), "{err}");

        // Owner's P-01 rule: 30 days + 1 ms past end is NOT withdrawable yet (30-day rule removed);
        // top-up succeeds at end + 30d + 1 and exact end + 365d, and refuses at end + 365d + 1 (code 36).
        let after_30d = (end_ms + 30 * 24 * 60 * 60 * 1_000 + 1).to_string();
        let early_withdraw_30d = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &after_30d,
            "float-withdraw",
            "0",
        ]);
        let err = execute(&early_withdraw_30d).unwrap_err();
        assert!(err.contains("vesting error 30"), "{err}");

        // P-03 + P-01: top-up past 365-day delay (float already withdrawable) is refused before building (code 36).
        let exact_delay = (end_ms + vesting_core::FLOAT_WITHDRAW_DELAY_MS).to_string();
        let at_delay_withdraw = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &exact_delay,
            "float-withdraw",
            "0",
        ]);
        let err = execute(&at_delay_withdraw).unwrap_err();
        assert!(err.contains("vesting error 30"), "{err}");

        let after_delay = (end_ms + vesting_core::FLOAT_WITHDRAW_DELAY_MS + 1).to_string();
        let past_delay_top_up = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &after_delay,
            "float-top-up",
            "0",
            "500",
            "--payer",
            &payer,
            "--yes",
        ]);
        let err = execute(&past_delay_top_up).unwrap_err();
        assert!(err.contains("code 36"), "{err}");

        // Withdraw before 365d past end is refused (code 30).
        let early_withdraw = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &end_ms.to_string(),
            "float-withdraw",
            "0",
        ]);
        let err = execute(&early_withdraw).unwrap_err();
        assert!(err.contains("vesting error 30"), "{err}");

        // Withdraw by non-creator is refused (code 28).
        let non_creator_withdraw = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &after_delay,
            "float-withdraw",
            "0",
            "--as-account",
            &bene,
        ]);
        let err = execute(&non_creator_withdraw).unwrap_err();
        assert!(err.contains("vesting error 28"), "{err}");

        // Dry run of float-withdraw after 365d delay reports dry run and leaves float intact.
        let dry_withdraw = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &after_delay,
            "--dry-run",
            "float-withdraw",
            "0",
        ]);
        let out = execute(&dry_withdraw).unwrap();
        assert!(out[0].contains("dry run"), "{out:?}");
        assert!(out[1].contains("1500 LEZ"), "{out:?}");

        // Real float-withdraw succeeds and zeroes float.
        let real_withdraw = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &after_delay,
            "float-withdraw",
            "0",
        ]);
        let out = execute(&real_withdraw).unwrap();
        assert!(out[0].contains("withdrew 1500 LEZ"), "{out:?}");
        assert!(out[1].contains("0 LEZ"), "{out:?}");

        // Second float-withdraw is refused (code 29).
        let err = execute(&real_withdraw).unwrap_err();
        assert!(err.contains("vesting error 29"), "{err}");

        // P-03: top-up on a cancelled schedule is refused (code 34).
        let cancel_cmd = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "cancel",
            "0",
        ]);
        execute(&cancel_cmd).unwrap();
        let cancelled_top_up = Cli::parse_from([
            "vesting",
            "--state",
            state.to_str().unwrap(),
            "--names",
            names_path.to_str().unwrap(),
            "--now",
            &now_str,
            "float-top-up",
            "0",
            "500",
            "--payer",
            &payer,
            "--yes",
        ]);
        let err = execute(&cancelled_top_up).unwrap_err();
        assert!(err.contains("code 34"), "{err}");
    }
}
