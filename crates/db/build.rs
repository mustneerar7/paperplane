//! Rebuilds the crate when a migration is added, since `embed_migrations!` does not notice
//! new migration folders by itself.

// Build scripts talk to Cargo through stdout.
#![allow(clippy::print_stdout)]

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
