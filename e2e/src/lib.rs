//! See tests/chain.rs; `vest-local-chain` (src/bin) serves the same chain for the deploy rehearsal.

#[cfg(feature = "chain")]
use std::path::Path;

/// A fresh sequencer home in `home` from LEZ's `local.json` (keys, a new channel, the genesis with
/// a random salt, so a new zone), as `sequencer_service setup --create-channel` makes it, then set
/// for local tests: 3 s blocks, no gossip.
#[cfg(feature = "chain")]
pub fn setup_home(home: &Path, local_json: &Path) {
    sequencer_service::SetupArgs {
        config: local_json.to_path_buf(),
        funding_public_key: "0101010101010101010101010101010101010101010101010101010101010100"
            .into(),
        create_channel: true,
    }
    .run(home)
    .expect("sequencer setup");
    let path = home.join("sequencer_config.json");
    let mut config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).expect("config")).expect("config json");
    config["block_create_timeout"] = serde_json::json!("3s");
    config["gossip"] = serde_json::Value::Null;
    if let Some(obj) = config.as_object_mut() {
        obj.remove("cross_zone");
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&config).expect("json")).expect("write");
}
