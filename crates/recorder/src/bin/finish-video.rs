//! Finishes a video again whose finishing has failed: `finish-video <folder of the recording> <file>`.

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(folder), Some(file)) = (arguments.next(), arguments.next()) else {
        return Err("needs the folder of a recording and the name of its video".into());
    };
    let folder = PathBuf::from(folder);
    let file = file.into_string().map_err(|_| "not a file name")?;
    let manifest = ai_meet_recorder::read_manifest(&folder)?;
    let video = ai_meet_recorder::finish_video(&folder, &manifest, &file)?;
    std::fs::rename(
        folder.join(ai_meet_recorder::finished_name(&file)),
        folder.join(&video.file),
    )?;
    println!("{}", serde_json::to_string(&video)?);
    Ok(())
}
