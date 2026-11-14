// `sqlx::migrate!` embeds the migrations when this crate builds: build again when one is added
// or changed, or floord (and tests) would run without it.
fn main() {
    println!("cargo:rerun-if-changed=../../migrations");
}
