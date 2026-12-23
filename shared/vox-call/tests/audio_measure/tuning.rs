//! AEC3's own configuration (feature `aec3-config`, which builds the module from source): the variants tried against
//! its defaults (ARCHITECTURE.md, "Audio", where the defaults are kept). A longer linear filter (`length_blocks`, 13
//! by default, 4 ms each) for long rooms and double talk, and an easier switch to the near end's tuning during double
//! talk (`dominant_nearend_detection`).

use crate::Candidate;
use vox_call::audio::{ApmSettings, CaptureProcessor, Chain, EchoCanceller3Config, RnNoise, WebRtcProcessing};

fn with(configure: fn(&mut EchoCanceller3Config)) -> Box<dyn CaptureProcessor> {
    let mut config = EchoCanceller3Config::default();
    configure(&mut config);
    let module = WebRtcProcessing::with_aec3_config(ApmSettings::default(), config).unwrap();
    Box::new(Chain(vec![Box::new(module), Box::new(RnNoise::default())]))
}

fn longer(config: &mut EchoCanceller3Config, blocks: usize) {
    config.filter.refined.length_blocks = blocks;
    config.filter.coarse.length_blocks = blocks;
}

fn easier(config: &mut EchoCanceller3Config) {
    config.suppressor.dominant_nearend_detection.enr_threshold = 0.1;
    config.suppressor.dominant_nearend_detection.snr_threshold = 15.0;
    config.suppressor.dominant_nearend_detection.trigger_threshold = 6;
}

pub fn candidates() -> Vec<Candidate> {
    vec![
        Candidate { name: "filter 20 blocks", make: || with(|config| longer(config, 20)) },
        Candidate { name: "filter 26 blocks", make: || with(|config| longer(config, 26)) },
        Candidate { name: "filter 40 blocks", make: || with(|config| longer(config, 40)) },
        Candidate { name: "near end easier", make: || with(easier) },
        Candidate { name: "filter 26 + easier", make: || with(|config| { longer(config, 26); easier(config) }) },
    ]
}
