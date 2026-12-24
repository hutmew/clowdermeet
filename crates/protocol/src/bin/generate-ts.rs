use std::path::Path;

fn main() -> Result<(), ts_rs::ExportError> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/src/generated");
    clowdermeet_protocol::typescript::export(&directory)
}
