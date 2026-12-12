pub mod archive;
pub mod disgen;

/// The version, such as "1.11". CI sets `GEDCOMPADRE_VERSION` from the
/// release; a local build says so instead.
pub fn version() -> &'static str {
    option_env!("GEDCOMPADRE_VERSION").unwrap_or("lokal")
}
