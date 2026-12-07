//! Prints the Names Wallet `propose_call` / `propose_private_call` arguments the module makes,
//! read from the network in the built-in profile: what the app hands to Names. For end-to-end
//! checks against Names Wallet.
//!
//! `cargo run -p vesting-module-core --example names_call -- create '<accounts json>' '<create row json>'`
//! `cargo run -p vesting-module-core --example names_call -- cancel '<accounts json>' <schedule account>`
//! `cargo run -p vesting-module-core --example names_call -- private-claim '<accounts json>' <schedule account> <Private/id>`

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: names_call create|cancel|irrevocable <accounts json> <row json | schedule account>\n       names_call private-claim <accounts json> <schedule account> <Private/id>";
    let dir = std::env::temp_dir().join(format!("vest-names-call-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let mut module = vesting_module_core::Module::new(&dir);
    let answer = match args.as_slice() {
        [what, accounts, arg] if matches!(what.as_str(), "create" | "cancel" | "irrevocable") => {
            println!("{}", module.configure(r#"{"signer":"names"}"#));
            println!("{}", module.set_accounts(accounts));
            match what.as_str() {
                "create" => module.create_call(arg),
                "cancel" | "irrevocable" => {
                    let imported: serde_json::Value =
                        serde_json::from_str(&module.import_schedule(arg)).expect("JSON");
                    let id = imported["id"]
                        .as_u64()
                        .unwrap_or_else(|| panic!("not imported: {imported}"));
                    if what == "cancel" {
                        module.cancel_call(id)
                    } else {
                        module.irrevocable_call(id)
                    }
                }
                _ => unreachable!(),
            }
        }
        [what, accounts, schedule_account, private_account] if what == "private-claim" => {
            println!("{}", module.configure(r#"{"signer":"names"}"#));
            println!("{}", module.set_accounts(accounts));
            let imported: serde_json::Value =
                serde_json::from_str(&module.import_schedule(schedule_account)).expect("JSON");
            let id = imported["id"]
                .as_u64()
                .unwrap_or_else(|| panic!("not imported: {imported}"));
            module.private_claim_call(id, private_account)
        }
        _ => {
            eprintln!("{usage}");
            let _ = std::fs::remove_dir_all(&dir);
            std::process::exit(2);
        }
    };
    println!("{answer}");
    let _ = std::fs::remove_dir_all(&dir);
}
