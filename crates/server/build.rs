fn main() {
    // sqlx::migrate! puts them into the program, but does not notice a new file on its own.
    println!("cargo:rerun-if-changed=migrations");
}
