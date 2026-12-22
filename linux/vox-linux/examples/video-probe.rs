//! Prints what the video probe finds on this machine (`vox_linux::probe`), a line per codec and direction, with
//! every candidate's outcome after it. `VOX_NUBIS_VIDEO=software` leaves the hardware out.

fn main() {
    let probe = vox_linux::probe::run(std::env::var("VOX_NUBIS_VIDEO").is_ok_and(|value| value == "software"));
    println!("{}", probe.summary());
    println!();
    for row in &probe.rows {
        for (element, outcome) in &row.tried {
            println!("{} {} {element}: {outcome:?}", row.codec.name(), row.direction.name());
        }
    }
}
