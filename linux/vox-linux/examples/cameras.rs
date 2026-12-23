//! The cameras as Vox Nubis's menus offer them, and how each would be asked (ARCHITECTURE.md, "Linux", "Media"):
//! each device's provider, its name in the menus (or "hidden"), what its caps say it sends, and the plans, best
//! first. With `--start`, the camera named (or the default) is started as a call starts it, and says how it went.
//!
//!     cargo run -p vox-linux --example cameras [-- --start [NAME]]

fn main() {
    println!("{}", vox_linux::media::camera_report(640, 360));
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() == Some("--start") {
        let name = arguments.next();
        match vox_linux::media::camera_from(None, name.as_deref(), None, 640, 360) {
            Ok((running, frames)) => {
                let frame = frames.recv_timeout(std::time::Duration::from_secs(5));
                println!("started through {}: {:?}", running.path(), frame.map(|frame| (frame.width, frame.height)));
            }
            Err(error) => println!("did not start: {error}"),
        }
    }
}
