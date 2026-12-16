//! `bennu`: the shipping binary (the node agent, the witness and the roles
//! the node runs), built for release without the `plants` feature
//! (`nix/bennu.nix`).

fn main() -> std::process::ExitCode {
    bennu_rig::cli::main_shipping()
}
