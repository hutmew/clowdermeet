use std::fs;
use std::path::Path;

#[test]
fn checked_in_typescript_is_current() {
    let fresh = tempfile::tempdir().unwrap();
    clowdermeet_protocol::typescript::export(fresh.path()).unwrap();

    let checked_in =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/src/generated/protocol.ts");
    assert_eq!(
        fs::read_to_string(checked_in).unwrap(),
        fs::read_to_string(fresh.path().join("protocol.ts")).unwrap(),
        "run `pnpm generate:types`",
    );
}
