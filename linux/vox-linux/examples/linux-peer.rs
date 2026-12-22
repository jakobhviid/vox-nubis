//! vox-call's lab peer (`shared/vox-call/examples/peer.rs`, which says what it does and prints) with this platform's
//! encoders and decoders: the video probe's, as the app has them, so a call can send and receive VP9, AV1 and H.264 as
//! well as VP8. `VOX_NUBIS_VIDEO=software` leaves the hardware out, as in the app; `VOX_NUBIS_CODECS` limits and
//! orders the codecs. GStreamer's plugins must be installed where it runs (lab/nextcloud-server/run-in-lab.sh has
//! them).
//!
//!   VOX_SERVER=... VOX_USER=bob VOX_APP_PASSWORD=... cargo run -p vox-linux --example linux-peer -- <token> [seconds] [--video] [...]

#[allow(dead_code)]
#[path = "../../../shared/vox-call/examples/peer.rs"]
mod peer;

#[tokio::main]
async fn main() {
    let probe = vox_linux::probe::probe();
    eprintln!("{}", probe.summary());
    peer::run(|options| {
        options.video_encoders = Some(vox_linux::encoder::encoder_factory(probe));
        options.video_decoder = Some(vox_linux::video::decoder_factory(probe, None, false));
    })
    .await
}
